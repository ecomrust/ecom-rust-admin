# ecom-rust-admin

Default admin portal. Fork this to customize the admin.

Supported kernel API: **v1** (`/api/v1/admin`).

## Build

Install Rust through rustup; `rust-toolchain.toml` selects the pinned version and the WebAssembly target.

```bash
sh build.sh
```

This writes `dist/index.html` and `dist/assets/`. Point the kernel at it with `ECOM_PORTALS__ADMIN_DIR=/path/to/ecom-rust-admin/dist` and open `/admin/`.

## Test

```bash
cargo test
```
