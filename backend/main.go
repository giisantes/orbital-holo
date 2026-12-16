// Command backend fetches orbital data (OMM/GP JSON) from CelesTrak a few
// times a day, keeps it in memory and on disk, and serves it to the client.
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

const celestrakURL = "https://celestrak.org/NORAD/elements/gp.php?GROUP=%s&FORMAT=json"

type cache struct {
	mu        sync.RWMutex
	data      []byte
	updatedAt time.Time
}

func (c *cache) get() ([]byte, time.Time) {
	c.mu.RLock()
	defer c.mu.RUnlock()
	return c.data, c.updatedAt
}

func (c *cache) set(b []byte) {
	c.mu.Lock()
	c.data, c.updatedAt = b, time.Now()
	c.mu.Unlock()
}

func fetch(ctx context.Context, group string) ([]byte, error) {
	ctx, cancel := context.WithTimeout(ctx, 60*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, fmt.Sprintf(celestrakURL, group), nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "orbital-holo (github.com/giisantes/orbital-holo)")
	resp, err := http.DefaultClient.Do(req)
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
	if !json.Valid(b) || !bytes.HasPrefix(bytes.TrimSpace(b), []byte("[")) {
		return nil, fmt.Errorf("celestrak returned non-JSON: %.120q", b)
	}
	return b, nil
}

// refresher downloads fresh data every `every`. `wait` delays the first
// download, so restarting the backend doesn't re-fetch data it already has.
func refresher(ctx context.Context, c *cache, group, diskPath string, every, wait time.Duration) {
	select {
	case <-ctx.Done():
		return
	case <-time.After(wait):
	}
	for {
		if b, err := fetch(ctx, group); err != nil {
			log.Printf("refresh failed (keeping old data): %v", err)
		} else {
			c.set(b)
			if err := os.WriteFile(diskPath, b, 0o644); err != nil {
				log.Printf("could not write disk cache: %v", err)
			}
			log.Printf("refreshed %q: %d bytes", group, len(b))
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(every):
		}
	}
}

func main() {
	addr := flag.String("addr", "127.0.0.1:8787", "listen address")
	group := flag.String("group", "active", "CelesTrak group (active, stations, starlink, ...)")
	every := flag.Duration("every", 6*time.Hour, "refresh interval (keep >= 2h)")
	dir := flag.String("cache-dir", "cache", "directory for the on-disk cache")
	flag.Parse()

	if *every < 2*time.Hour {
		log.Fatal("-every must be at least 2h to respect CelesTrak's update cycle")
	}
	if err := os.MkdirAll(*dir, 0o755); err != nil {
		log.Fatal(err)
	}
	diskPath := filepath.Join(*dir, *group+".json")

	c := &cache{}
	// Serve the last saved copy straight away. If it's younger than the refresh
	// interval, wait out the remainder before downloading again: CelesTrak
	// answers 403 to repeat downloads within its ~2h update cycle.
	var wait time.Duration
	if info, err := os.Stat(diskPath); err == nil {
		if b, err := os.ReadFile(diskPath); err == nil && json.Valid(b) {
			c.set(b)
			wait = max(0, *every-time.Since(info.ModTime()))
			log.Printf("loaded disk cache %s (next download in %s)", diskPath, wait.Round(time.Minute))
		}
	}
	go refresher(context.Background(), c, *group, diskPath, *every, wait)

	mux := http.NewServeMux()
	mux.HandleFunc("GET /api/gp", func(w http.ResponseWriter, r *http.Request) {
		b, at := c.get()
		if b == nil {
			http.Error(w, "data not loaded yet", http.StatusServiceUnavailable)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Access-Control-Allow-Origin", "*")
		w.Header().Set("Last-Modified", at.UTC().Format(http.TimeFormat))
		w.Header().Set("Cache-Control", "public, max-age=600")
		w.Write(b)
	})
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte("ok"))
	})

	srv := &http.Server{
		Addr:              *addr,
		Handler:           mux,
		ReadHeaderTimeout: 5 * time.Second,
		WriteTimeout:      30 * time.Second,
	}
	log.Printf("listening on %s", *addr)
	log.Fatal(srv.ListenAndServe())
}
