# Orbital Holo

A spinnable hologram globe showing every tracked active satellite in real time.
Click a satellite (coming soon) to zoom in on a rotating 3D hologram of it with
its details: name, crew, mass, size, speed and launch date.

| Part | Tech | Job |
|---|---|---|
| `client/` | Rust, [Bevy](https://bevyengine.org) 0.19, `sgp4`, `rayon` | Renders the globe and works out satellite positions |
| `backend/` | Go (standard library only) | Fetches orbital data from CelesTrak a few times a day, caches it and serves it to the client |

## Running it

You need Rust (via `rustup`) and Go 1.22+.
On Arch: `sudo pacman -S rustup go alsa-lib systemd-libs wayland libxkbcommon` then `rustup default stable`.

```sh
# Terminal 1: data backend (first start downloads the data, ~10 s)
cd backend && go run .

# Terminal 2: the globe (first build takes a while: Bevy is large)
cd client && cargo run --release
```

Offline: save `https://celestrak.org/NORAD/elements/gp.php?GROUP=active&FORMAT=json`
once and run `cargo run --release -- path/to/active.json`.

Controls: left-drag to rotate, scroll to zoom.

## How it stays smooth

Running SGP4 for ~12,000 satellites every frame wastes CPU. Instead the client:

1. runs SGP4 for everything **once a second**, split across all cores with `rayon`;
2. each frame, moves every dot along its velocity (`position + velocity × Δt`),
   which is accurate to well under 1 km over one second (see the unit test);
3. draws all dots with one shared mesh and material so Bevy batches them.

The backend means visitors never hit CelesTrak directly; it refreshes at most every
6 hours (CelesTrak asks for no more than once per ~2-hour update).

## Code layout (client)

- `orbit.rs`: pure orbit maths, no Bevy, unit-tested
- `source.rs`: where data comes from (`SatelliteSource` trait: backend, file, or test fixture)
- `satellites.rs`: Bevy plugin for snapshots and moving the dots
- `camera.rs`: orbit camera controls

## Roadmap

- [x] **M1**: globe + all active satellites moving live
- [ ] **M2**: click to select, info panel (name, speed, altitude, launch date from SATCAT)
- [ ] **M3**: zoom animation, hologram shader, 3D models (NASA models + generic ones by type)
- [ ] **M4**: mass/size from GCAT, crew info, debris toggle, upcoming launches, WebAssembly build

Known simplification in M1: the globe has no texture and doesn't rotate with the Earth
yet (positions are in an inertial frame). M2 adds Earth rotation (GMST) with the texture.

## Data sources

- Orbital elements: [CelesTrak](https://celestrak.org)

## Licence

Code is MIT licensed (see `LICENSE`). Orbital data comes from CelesTrak and is not covered by this licence.
