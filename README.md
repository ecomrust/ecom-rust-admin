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

The browser test needs Node 22.3 or later, Google Chrome, and an `ecom` kernel binary. It starts its own kernel with a temporary SQLite database:

```bash
sh build.sh
ECOM_BIN=/path/to/ecom node e2e/admin.e2e.mjs
```

Set `CHROME_BIN` to use another Chrome, and `E2E_SCREENSHOTS=<dir>` to save screenshots. Without `ECOM_BIN` the script skips.

The Stripe payment method steps use the `stripe-mock` binary from the kernel's `ecom-test-support` crate. The test looks for it beside `ECOM_BIN`, or at `STRIPE_MOCK_BIN` when that is set. Without it those steps are skipped and the test says so.

Staff edit store name, mail, hold minutes, and the return window from Settings → Store. A blank return window means unlimited returns.

Staff import and export product and customer CSV from the product and customer lists, and from Settings → Imports and exports. The portal uploads the file and maps columns; the kernel parses the CSV.

Order detail lists returns. Staff create a return from shipped items, then approve, receive, restock resellable units, refund, or cancel it there.
