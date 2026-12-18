# Wanguan Downloader Rust Core

This crate owns task state, transfers, scheduling, persistence, and background media actions. Native Messaging lives in `native_clients`; shared protocol and client code live in `crates/`. There is one current Core build.

The desktop presenter and Native Messaging Host use the shared [client](../crates/client/) and [protocol](../crates/protocol/). Neither depends on the Core implementation. See [workspace boundaries](../docs/architecture/native-workspace.md).

Run these commands from the repository root.

```powershell
cargo test --locked -p wanguan-native-shell --lib -- --test-threads=1
cargo build --locked -p wanguan-native-shell --bin wanguan-engine
cargo build --locked -p wanguan-native-clients --bin WanguanNativeHost
```

The Core owns SQLite and serves the Slint workbench, browser host and native presenter only over the v7 named-pipe contract. Only the current protocol and database schema are supported; older data is never imported automatically.
