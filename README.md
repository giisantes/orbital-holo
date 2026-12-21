# Orbital Holo

**A live 3D globe of every tracked satellite, in your browser.** Spin it, search it,
click any dot to see what it is, and find out what's passing over you tonight.

**[Open the live site](https://giisantes.github.io/orbital-holo/)**: works on phones too.

![Orbital Holo: the ISS selected on a spinning globe of satellites](docs/demo.gif)

- **~17,000 real satellites**, positioned with SGP4 from CelesTrak data refreshed every 6 hours
- **Click or search** (name, NORAD ID or designator) for what it is, who launched it, where it is now and its orbit
- **What's above me?** Passes over your location in the next 12 hours, flagged when visible to the eye; predictions match [Skyfield](https://rhodesmill.org/skyfield/) to within seconds
- **Runs anywhere**: one Rust codebase for desktop and the web (WebAssembly), no server needed

## How it's built

| Part | Tech | Job |
|---|---|---|
| `client/` | Rust, [Bevy](https://bevyengine.org) 0.19, `sgp4`, egui | The app: globe, satellites, panels, pass prediction. Builds for desktop and WebAssembly |
| `backend/` | Go (standard library only) | Local development: caches CelesTrak data and serves it to the desktop app |
| `.github/workflows/` | GitHub Actions | Builds the web version and refreshes its data every 6 hours on GitHub Pages |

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

### Web version

The same client compiles to WebAssembly and runs in the browser (WebGL2). A GitHub
Action (`.github/workflows/pages.yml`) builds it on every push to `main` and every 6 hours,
downloads fresh CelesTrak data once per run, and publishes both to GitHub Pages: no
server needed, and CelesTrak sees one download per update rather than one per visitor.

To build and try it locally (with the backend's cached data):

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130   # must match client/Cargo.lock
sudo pacman -S binaryen                            # wasm-opt 120+ (older versions break the build)
./web/build.sh && python3 -m http.server -d web/dist 8000   # then open localhost:8000
```

On the web, orbit maths runs on one core (browsers only allow threads with headers
GitHub Pages can't set), which is why updates are spread across frames. The
download is about 11 MB compressed; Bevy is trimmed to the features the app uses.

Offline: save `https://celestrak.org/NORAD/elements/gp.php?GROUP=active&FORMAT=json`
once and run `cargo run --release -- path/to/active.json`.

Controls (touch: one finger rotates, pinch zooms, tap selects): hover a dot to see its name, click it to select it (ring, label, orbit and an info panel with what it is, where it is right now, its orbit and links to find out more), `Esc` to clear; search by name, NORAD ID or designator in the sidebar to select a satellite and swing the camera to it; left-drag to rotate (let go mid-drag to throw it), scroll to zoom, `Space` to pause/resume rotation, `S` to show/hide Starlink, `C` to show/hide other mega-constellations (OneWeb, Kuiper, Qianfan), `H` to hide/show every satellite (leaving just the globe), `Tab` to show/hide the sidebar. The sidebar has checkboxes for every layer (stations, station orbits, Starlink, other constellations, other satellites) and for auto-rotate. The globe drifts slowly on its own (pausing while you hold the left button); turn this off with the Auto-rotate checkbox.

Colours: cyan (#00FFFF) = crewed stations (ISS, Tiangong) with their orbit drawn, amber = other satellites, dim blue = mega-constellations.

## How it stays smooth

Running SGP4 for ~12,000 satellites every frame wastes CPU. Instead the client:

1. re-runs SGP4 for a slice of the satellites each frame, so every satellite is
   refreshed about twice a second and no single frame does the whole ~6 ms job
   (in parallel with `rayon` on desktop, on one core on the web);
2. each frame, moves every dot along its velocity from its own last update
   (`position + velocity × Δt`), accurate to well under 1 km (see the unit test);
3. draws all dots with one shared mesh and material so Bevy batches them.

The backend means visitors never hit CelesTrak directly; it refreshes at most every
6 hours (CelesTrak asks for no more than once per ~2-hour update).

## Code layout (client)

- `orbit.rs`: pure orbit maths, no Bevy, unit-tested
- `source.rs`: where data comes from (backend, file, or files next to the web page), loaded in the background
- `satellites.rs`: Bevy plugin for snapshots and moving the dots
- `earth.rs`: hologram Earth (coastlines, grid, sidereal rotation)
- `holo.rs` + `holo.wgsl`: hologram material (fresnel rim, scan lines) for the models
- `model.rs`: spinning hologram model of the selected object in the info panel
- `camera.rs`: orbit camera controls (drag, throw momentum, auto-rotate)
- `picking.rs`: pure screen-space picking maths (nearest dot, Earth occlusion, click vs drag)
- `selection.rs`: hover and click selection, rings, labels, selected orbit
- `info_panel.rs`: details panel for the selected satellite
- `layout.rs`: responsive panel sizing (side panels on wide windows, bottom sheet on narrow ones)
- `catalog.rs`: SATCAT records (launch date, owner, type, size) joined by NORAD ID
- `search.rs`: ranked search by name, NORAD ID or designator
- `passes.rs`: pass prediction (look angles, Sun position, Earth's shadow), checked against Skyfield
- `above_me.rs`: "What's above me?" search, spread across frames; browser geolocation
- `touch.rs`: touch gestures (drag, pinch, tap)
- `links.rs`: "find out more" links (Heavens-Above, N2YO, In-The-Sky.org) built only from the NORAD ID
- `skychart.rs`: the "how to spot it" sky chart (stars from `data/sky.json`, Yale BSC via d3-celestial, BSD-3)
- `advanced.rs`: advanced mode (elements, uncertainty model, RA/Dec, terminator, ground track, coverage footprint, Earth's shadow)
- `conjunctions.rs`: close approaches to the selected object over the next 24 h, searched a little each frame
- `export.rs` + `export_ui.rs`: CSV (elements, passes, pointing along a pass) and CCSDS OMM export; saved to Downloads on desktop, downloaded in the browser
- `extras.rs` + `scripts/extras.py`: mass and size (GCAT), station crews and upcoming launches (Launch Library 2), built by the Pages workflow
- `lookup.rs`: place-name search and Wikipedia article lookup
- `sidebar.rs`: collapsible sidebar (egui) with layer toggles

## Roadmap

- [x] **M1**: globe + all active satellites moving live
- [x] **M2**: real Earth and interaction
  - [x] glowing coastlines + lat/long grid, globe rotates with real sidereal time
  - [x] collapsible sidebar with layer toggles, hide-all, auto-rotate with momentum
  - [x] click to select, hover names
  - [x] info panel (speed, altitude, position, launch date, owner from SATCAT) and search by name / NORAD ID
  - [x] Wikipedia link for the selected object, looked up on Wikidata by NORAD ID
- [x] **Web**: WebAssembly build on GitHub Pages, touch controls (drag, pinch, tap), orbital data
  refreshed by a scheduled GitHub Action so no server is needed
- [ ] **What's above me?** (simple mode)
  - [x] your location (browser location or latitude/longitude), passes over the next 12 h with
    time, duration, peak height and direction, flagged when visible to the eye; click one to see it
  - [ ] a simple sky view, and a spotting guide: a small star chart with constellation lines
    showing the satellite's track and times across the sky
  - [x] "how to spot it" sky chart: stars, constellations and the pass track with times
  - [x] place-name search (Open-Meteo geocoding) and an amber "you are here" pin
- [x] **M3**: zoom animation, hologram-shaded spinning procedural models by object type with detailed models of the ISS, Tiangong, Hubble and Starlink
- [x] **M4**: mass/size from GCAT, who is on board the stations, debris layer (major break-ups), upcoming launches
- [x] **M5**: advanced mode: orbital elements, rough position uncertainty and what it means for a pass (± seconds, ± degrees), RA/Dec at the peak, day/night line, ground track
  - [x] pointing along the whole pass for telescope users: az/el and RA/Dec every 30 s, copyable as CSV
  - [x] orbital elements and derived values, data age, ground tracks, day/night terminator
  - [x] coverage footprint (horizon and 10° circles), the part of the orbit in Earth's shadow, and when it next enters or leaves it
  - [x] close approaches (screening only: each miss distance comes with its rough error, and ones the data can't resolve are labelled)
  - [x] CSV export (elements, passes, pass track) and OMM export (CCSDS 502.0-B-2, keyword=value)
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

Other data and its terms:

- Mass and size: [GCAT](https://planet4589.org/space/gcat/) by Jonathan McDowell (CC BY 4.0).
- Station crews and upcoming launches: [Launch Library 2](https://thespacedevs.com/llapi) by The Space Devs.
- Stars and constellation lines: the Yale Bright Star Catalogue via [d3-celestial](https://github.com/ofrohn/d3-celestial) by Olaf Frohn (BSD-3-Clause, see `client/data/LICENSE-d3-celestial`).
- Place search: [Open-Meteo geocoding](https://open-meteo.com/en/docs/geocoding-api) (CC BY 4.0). Wikipedia links: [Wikidata](https://www.wikidata.org/) (CC0).
