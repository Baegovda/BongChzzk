# notify / watcher (no tray)
- Tray icon removed (user: the app must not live in the tray). Closing the window saves settings and calls `std::process::exit(0)` so no worker thread keeps the process alive.
- Startup timing goes to `startup.log` next to the exe (`src/timing.rs`). wgpu is limited to DX12 for faster startup.
