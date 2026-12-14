# gateway-platform

Layer 0 foundation primitives for `runvil-gateway`, with zero workspace crate
dependencies and a single flat root facade (`PlatformError`):

- Crash-safe atomic file writes (`write_atomic`, `atomic_replace`,
  `atomic_replace_private`, `atomic_save`, `atomic_create_new`,
  `atomic_link_new`), owner-only file creation (`create_owner_only`), and
  startup orphan temporary-file cleanup (`sweep_orphans`).
- Single-instance lock and `gateway.json` discovery file publishing and health
  probing (`InstanceGuard`, `InstanceLock`, `Published`, `Live`,
  `take_instance_lock`, `publish`, `withdraw`, `live_elsewhere`).
- Windows Job Objects, bounded subprocess execution, and detached process and
  browser spawning (`Tree`, `spawn_tied`, `spawn_tree`, `run_with_limit`,
  `run_stdout_with_limit`, `start_detached`, `open_url_detached`).
- Outbound HTTP client builder with system-proxy and loopback bypass, canonical
  loopback URL detection, GitHub host-allowlist policy, and digest-verified
  release-asset downloading (`outside_client`, `is_loopback_url`,
  `GitHubAsset`, `download_github_asset`).
- Safe `.zip` and `.tar.gz` extraction (`unpack`, `unpack_beside`).
- Singleflight background work deduplication (`Shared<K, V>`, `Outcome<V>`).
- OS drive classification, network-path detection, protected-folder rules,
  scan-folder checks, and symlink traversal guards (`PathPolicy`, `Drives`,
  `DrivePlace`).
- CPU, RAM, disk, and GPU hardware probing (`System`, `Report`, `Card`,
  `Hardware`, `HardwareTools`, `NvidiaCard`, `NvidiaMigSlice`, `free_space`,
  `drive_space`, `ggml_backend`).
- Coalescing RAII progress summary tracker (`Progress`, `Summary`, `Task`,
  `Voice`).
- Structured log sink, secret redaction, log rotation, cursor reads, SHA-256
  digests, and ZIP log export (`Sink`, `Secrets`, `Level`, `Logs`, `mask`).
