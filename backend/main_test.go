package main

import (
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestHandlerServesCachedJSONOr503(t *testing.T) {
	gp := &dataset{name: "active"}
	satcat := &dataset{name: "satcat-active"}
	mux := newMux(gp, satcat)

	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, httptest.NewRequest("GET", "/api/satcat", nil))
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("before data: got %d, want 503", rec.Code)
	}

	satcat.set([]byte(`[{"NORAD_CAT_ID":25544}]`))
	rec = httptest.NewRecorder()
	mux.ServeHTTP(rec, httptest.NewRequest("GET", "/api/satcat", nil))
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), "25544") {
		t.Fatalf("after data: got %d %q", rec.Code, rec.Body.String())
	}
	if got := rec.Header().Get("Content-Type"); got != "application/json" {
		t.Errorf("content type %q", got)
	}

	rec = httptest.NewRecorder()
	mux.ServeHTTP(rec, httptest.NewRequest("POST", "/api/gp", nil))
	if rec.Code != http.StatusMethodNotAllowed {
		t.Errorf("POST: got %d, want 405", rec.Code)
	}
}

func TestFetchRejectsNonJSONAndErrors(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/ok":
			w.Write([]byte(` [{"a":1}]`))
		case "/text":
			w.Write([]byte("GP data has not updated since your last successful download"))
		case "/forbidden":
			w.WriteHeader(http.StatusForbidden)
		}
	}))
	defer srv.Close()
	ctx := context.Background()

	if _, err := fetchJSONArray(ctx, srv.Client(), srv.URL+"/ok"); err != nil {
		t.Errorf("valid array rejected: %v", err)
	}
	if _, err := fetchJSONArray(ctx, srv.Client(), srv.URL+"/text"); err == nil {
		t.Error("plain-text body accepted")
	}
	if _, err := fetchJSONArray(ctx, srv.Client(), srv.URL+"/forbidden"); err == nil {
		t.Error("403 accepted")
	}
}

func TestFreshDiskCacheDelaysDownload(t *testing.T) {
	dir := t.TempDir()
	d := &dataset{name: "x", every: 6 * time.Hour}
	if wait := d.loadFromDisk(dir); wait != 0 {
		t.Fatalf("no cache: wait %s, want 0", wait)
	}

	path := filepath.Join(dir, "x.json")
	os.WriteFile(path, []byte(`[]`), 0o644)
	if wait := d.loadFromDisk(dir); wait < 5*time.Hour {
		t.Errorf("fresh cache: wait %s, want ~6h", wait)
	}

	old := time.Now().Add(-7 * time.Hour)
	os.Chtimes(path, old, old)
	if wait := d.loadFromDisk(dir); wait != 0 {
		t.Errorf("stale cache: wait %s, want 0", wait)
	}

	os.WriteFile(path, []byte("not json"), 0o644)
	if wait := d.loadFromDisk(dir); wait != 0 {
		t.Errorf("corrupt cache should be ignored, wait %s", wait)
	}
}
