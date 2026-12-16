#!/usr/bin/env bash
# Starts the backend, waits until it is serving data, runs the client,
# and stops the backend again when the client window closes.
set -euo pipefail
cd "$(dirname "$0")"

ADDR="127.0.0.1:8787"

echo "Building backend..."
(cd backend && go build -o ../.bin/backend .)

# Reuse a backend that's already running instead of failing on the port.
if curl -sf -o /dev/null "http://$ADDR/api/gp"; then
    echo "Backend already running on $ADDR"
else
    (cd backend && ../.bin/backend -addr "$ADDR") &
    BACKEND_PID=$!
    trap 'kill "$BACKEND_PID" 2>/dev/null || true' EXIT

    echo "Waiting for satellite data..."
    for _ in $(seq 1 60); do
        curl -sf -o /dev/null "http://$ADDR/api/gp" && break
        if ! kill -0 "$BACKEND_PID" 2>/dev/null; then
            echo "Backend exited. See the log above." >&2
            exit 1
        fi
        sleep 1
    done
    # The catalogue (launch dates, owners) can arrive a little later on first
    # run. Wait briefly for it, but the globe works without it.
    for _ in $(seq 1 30); do
        curl -sf -o /dev/null "http://$ADDR/api/satcat" && break
        sleep 1
    done
fi

(cd client && cargo run --release)
