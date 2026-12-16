# Orbital Holo

A spinnable hologram globe showing every tracked active satellite in real time.
Click a satellite (coming soon) to zoom in on a rotating 3D hologram of it with
its details: name, crew, mass, size, speed and launch date.

| Part | Tech | Job |
|---|---|---|
| `client/` | Rust, [Bevy](https://bevyengine.org) 0.19, `sgp4`, `rayon` | Renders the globe and works out satellite positions |
| `backend/` | Go (standard library only) | Fetches orbital data (every 6 h) and the satellite catalogue (daily) from CelesTrak, caches them and serves them to the client |

## Running it

You need Rust (via `rustup`) and Go 1.22+.
On Arch: `sudo pacman -S rustup go alsa-lib systemd-libs wayland libxkbcommon` then `rustup default stable`.

```sh
./run.sh
```

This builds and starts the backend, waits until it has satellite data, opens the
globe, and stops the backend when you close the window. The first build of the
client takes several minutes: Bevy is large.

To run the parts separately, start `cd backend && go run .` and leave it running,
then `cd client && cargo run --release` in a second terminal.

Offline: save `https://celestrak.org/NORAD/elements/gp.php?GROUP=active&FORMAT=json`
once and run `cargo run --release -- path/to/active.json`.

Controls: hover a dot to see its name, click it to select it (ring, label, orbit and an info panel with what it is, where it is right now, its orbit and links to find out more), `Esc` to clear; search by name, NORAD ID or designator in the sidebar to select a satellite and swing the camera to it; left-drag to rotate (let go mid-drag to throw it), scroll to zoom, `Space` to pause/resume rotation, `S` to show/hide Starlink, `C` to show/hide other mega-constellations (OneWeb, Kuiper, Qianfan), `H` to hide/show every satellite (leaving just the globe), `Tab` to show/hide the sidebar. The sidebar has checkboxes for every layer (stations, station orbits, Starlink, other constellations, other satellites) and for auto-rotate. The globe drifts slowly on its own (pausing while you hold the left button); turn this off with the Auto-rotate checkbox.

Colours: cyan (#00FFFF) = crewed stations (ISS, Tiangong) with their orbit drawn, amber = other satellites, dim blue = mega-constellations.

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
- `earth.rs`: hologram Earth (coastlines, grid, sidereal rotation)
- `camera.rs`: orbit camera controls (drag, throw momentum, auto-rotate)
- `picking.rs`: pure screen-space picking maths (nearest dot, Earth occlusion, click vs drag)
- `selection.rs`: hover and click selection, rings, labels, selected orbit
- `info_panel.rs`: details panel for the selected satellite
- `layout.rs`: responsive panel sizing (side panels on wide windows, bottom sheet on narrow ones)
- `catalog.rs`: SATCAT records (launch date, owner, type, size) joined by NORAD ID
- `search.rs`: ranked search by name, NORAD ID or designator
- `links.rs`: "find out more" links (Heavens-Above, N2YO, In-The-Sky.org) built only from the NORAD ID
- `sidebar.rs`: collapsible sidebar (egui) with layer toggles

## Roadmap

- [x] **M1**: globe + all active satellites moving live
- [x] **M2**: real Earth and interaction
  - [x] glowing coastlines + lat/long grid, globe rotates with real sidereal time
  - [x] collapsible sidebar with layer toggles, hide-all, auto-rotate with momentum
  - [x] click to select, hover names
  - [x] info panel (speed, altitude, position, launch date, owner from SATCAT) and search by name / NORAD ID
- [ ] **Web**: WebAssembly build on GitHub Pages, touch controls (drag, pinch, tap), orbital data
  refreshed by a scheduled GitHub Action so no server is needed
- [ ] **What's above me?** (simple mode): your location, upcoming visible passes in plain words
  ("ISS, north-west, bright, next 3 minutes"), a simple sky view, and a spotting guide: a small
  star chart with constellation lines showing the satellite's track and times across the sky
- [ ] **M3**: zoom animation, hologram shader, 3D models (NASA models + generic ones by type)
- [ ] **M4**: mass/size from GCAT, crew info, debris toggle, upcoming launches
- [ ] **M5**: advanced mode (off by default, enabled in settings) for hobbyists and professionals
  - precise pass predictions and az/el, RA/Dec along the track for telescope users
  - orbital elements and derived values, data age, ground tracks, day/night terminator and Earth's shadow, coverage footprint
  - close approaches between objects, CSV/OMM export
  - **uncertainty on every number**: the backend keeps orbital-data history and measures prediction
    error (old data predicted forward vs. newer data) per orbit regime and data age; errors are shown as
    along-track-stretched ellipsoids and carried into derived values by sampling (e.g. "rises 21:14:32 ± 8 s");
    stale data and manoeuvring satellites are flagged instead of given a false ±; operator ephemerides
    (CelesTrak SupGP) used where available

Satellite positions are in the TEME inertial frame. Rather than converting
every satellite to Earth-fixed coordinates, the globe itself is rotated by
Greenwich Mean Sidereal Time each frame: one transform instead of thousands.

## Data sources

- Orbital elements: [CelesTrak](https://celestrak.org)
- Coastlines: [Natural Earth](https://www.naturalearthdata.com) 1:50m (public domain)
- Fonts: [Orbitron](https://github.com/theleagueof/orbitron) (headings) and [Exo 2](https://github.com/googlefonts/Exo-2.0) (body), both SIL Open Font License 1.1, see `client/assets/fonts/OFL-*.txt`

## Licence

Code is MIT licensed (see `LICENSE`). Orbital data comes from CelesTrak and is not covered by this licence. The bundled Orbitron and Exo 2 fonts are under the SIL Open Font License.
