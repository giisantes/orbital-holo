// Command backend fetches data from CelesTrak on a schedule, keeps it in
// memory and on disk, and serves it to the client:
//
//	GET /api/gp      orbital elements (OMM JSON), refreshed every 6 h
//	GET /api/satcat  satellite catalogue (launch date, owner, type...), refreshed daily
//
// CelesTrak updates GP data roughly every 2 hours and asks that clients do
// not fetch more often than that, so every visitor reads our cache instead.
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"sync"
	"time"
)

// dataset is one CelesTrak download that we cache and serve.
type dataset struct {
	name  string        // file name in the cache dir and log label
	url   string        // CelesTrak URL
	every time.Duration // refresh interval

	mu   sync.RWMutex
	data []byte
}

func (d *dataset) get() []byte {
	d.mu.RLock()
	defer d.mu.RUnlock()
	return d.data
}

func (d *dataset) set(b []byte) {
	d.mu.Lock()
	d.data = b
	d.mu.Unlock()
}

// fetchJSONArray downloads url and accepts the body only if it's a JSON array.
func fetchJSONArray(ctx context.Context, client *http.Client, url string) ([]byte, error) {
	ctx, cancel := context.WithTimeout(ctx, 60*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "orbital-holo (github.com/giisantes/orbital-holo)")
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("celestrak returned %s", resp.Status)
	}
	// Cap the body size so a bad response can't exhaust memory.
	b, err := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	if err != nil {
		return nil, err
	}
	// CelesTrak sometimes answers 200 with a plain-text message (bad query,
	// rate limit). Never cache anything that isn't a JSON array.
	if !isJSONArray(b) {
		return nil, fmt.Errorf("celestrak returned non-JSON: %.120q", b)
	}
	return b, nil
}

func isJSONArray(b []byte) bool {
	return json.Valid(b) && bytes.HasPrefix(bytes.TrimSpace(b), []byte("["))
}

// loadFromDisk serves the last saved copy straight away and returns how long
// to wait before the first download. CelesTrak answers 403 to repeat
// downloads within its update cycle, so a fresh copy isn't re-fetched.
func (d *dataset) loadFromDisk(dir string) time.Duration {
	path := filepath.Join(dir, d.name+".json")
	info, err := os.Stat(path)
	if err != nil {
		return 0
	}
	b, err := os.ReadFile(path)
	if err != nil || !isJSONArray(b) {
		return 0
	}
	d.set(b)
	wait := max(0, d.every-time.Since(info.ModTime()))
	log.Printf("%s: loaded disk cache (next download in %s)", d.name, wait.Round(time.Minute))
	return wait
}

// refresh downloads every `d.every`, after an initial `wait`.
func (d *dataset) refresh(ctx context.Context, client *http.Client, dir string, wait time.Duration) {
	path := filepath.Join(dir, d.name+".json")
	for {
		select {
		case <-ctx.Done():
			return
		case <-time.After(wait):
		}
		wait = d.every
		b, err := fetchJSONArray(ctx, client, d.url)
		if err != nil {
			log.Printf("%s: refresh failed (keeping old data): %v", d.name, err)
			continue
		}
		d.set(b)
		if err := os.WriteFile(path, b, 0o644); err != nil {
			log.Printf("%s: could not write disk cache: %v", d.name, err)
		}
		log.Printf("refreshed %q: %d bytes", d.name, len(b))
	}
}

// handler serves a dataset's cached JSON, or 503 until the first copy arrives.
func (d *dataset) handler() http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		b := d.get()
		if b == nil {
			http.Error(w, d.name+" not loaded yet", http.StatusServiceUnavailable)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Access-Control-Allow-Origin", "*")
		w.Header().Set("Cache-Control", "public, max-age=600")
		w.Write(b)
	}
}

func newMux(gp, satcat *dataset) *http.ServeMux {
	mux := http.NewServeMux()
	mux.Handle("GET /api/gp", gp.handler())
	mux.Handle("GET /api/satcat", satcat.handler())
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte("ok"))
	})
	return mux
}

func main() {
	addr := flag.String("addr", "127.0.0.1:8787", "listen address")
	group := flag.String("group", "active", "CelesTrak group (active, stations, starlink, ...)")
	every := flag.Duration("every", 6*time.Hour, "orbital data refresh interval (keep >= 2h)")
	dir := flag.String("cache-dir", "cache", "directory for the on-disk cache")
	flag.Parse()

	if *every < 2*time.Hour {
		log.Fatal("-every must be at least 2h to respect CelesTrak's update cycle")
	}
	if err := os.MkdirAll(*dir, 0o755); err != nil {
		log.Fatal(err)
	}

	gp := &dataset{
		name:  *group,
		url:   fmt.Sprintf("https://celestrak.org/NORAD/elements/gp.php?GROUP=%s&FORMAT=json", *group),
		every: *every,
	}
	satcat := &dataset{
		name:  "satcat-" + *group,
		url:   fmt.Sprintf("https://celestrak.org/satcat/records.php?GROUP=%s&FORMAT=json", *group),
		every: 24 * time.Hour, // the catalogue changes slowly
	}
	client := &http.Client{}
	ctx := context.Background()
	for _, d := range []*dataset{gp, satcat} {
		go d.refresh(ctx, client, *dir, d.loadFromDisk(*dir))
	}

	srv := &http.Server{
		Addr:              *addr,
		Handler:           newMux(gp, satcat),
		ReadHeaderTimeout: 5 * time.Second,
		WriteTimeout:      30 * time.Second,
	}
	log.Printf("listening on %s", *addr)
	log.Fatal(srv.ListenAndServe())
}
