---
title: Download files upload privately and order downloads follow the fulfillments
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-digital-and-pickup-22fb
id: l-7c6d9115
scope: repo
status: active
src: agent
touches:
  - src/api.rs
  - src/editor.rs
  - src/locales/en.json
  - src/orders.rs
  - src/product_form.rs
---

## Decided
- `AssetForm::upload` in `src/editor.rs` sends download files only through the private upload helper. It keeps the uploaded file and the attach key after a lost answer, so retrying the same asset does not store the file twice or attach it twice.
- The Digital assets card needs `write_media` as well as `write_products` to upload, because the kernel's file upload requires `write_media`.
- `DeliveryOptions::choose` keeps a product's saved profile when it already has the chosen kind, so switching away and back leaves nothing to save.
- The Downloads card in `src/orders.rs` appears when a fulfillment is digital or links exist. Admin order lines do not mark digital items, so without `read_fulfillments` only issued links reveal them.
- `Download` leaves out the token and download URL, since staff do not need them.
- After a capture, `Downloads::await_delivery` waits a few seconds while the page is busy for the kernel's queued digital delivery. Refresh downloads covers a slower one.
## Watch out
- Every order detail write rereads the download links, because payment and fulfillment changes alter whether a link works.
In the code: `src/editor.rs` `AssetForm`, `DeliveryOptions`; `src/orders.rs` `Download`, `Downloads`, `has_downloads`.
