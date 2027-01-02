// Drives the built admin portal in headless Chrome against a live ecom kernel.
// Usage: ECOM_BIN=/path/to/ecom node e2e/admin.e2e.mjs
import assert from "node:assert/strict";
import { createHmac, randomUUID } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import { startBrowser, startKernel, until } from "./harness.mjs";

const bin = process.env.ECOM_BIN;
if (!bin) {
  console.error("ECOM_BIN is unset");
  process.exit(1);
}
if (!existsSync(bin)) {
  console.error(`ECOM_BIN is missing: ${bin}`);
  process.exit(1);
}
const deskArchive = "/agent/repos/ecom-rust/plugins/acme.desk/dist/acme.desk-1.0.0.ecompkg";
const deskKey = "/agent/repos/ecom-rust/plugins/acme.desk/keys/acme-2026-01.pub";
if (!existsSync(deskArchive)) {
  console.error(`plugin archive is missing: ${deskArchive}`);
  process.exit(1);
}
const dist = fileURLToPath(new URL("../dist", import.meta.url));
if (!existsSync(join(dist, "index.html"))) {
  console.error("dist/ is missing; run sh build.sh first");
  process.exit(1);
}
const shots = process.env.E2E_SCREENSHOTS;
const email = "owner@example.com";
const password = "correct-horse-battery";
const loadError = "Could not load this page. Retry, or sign in again if the session expired.";
const saveError = "Could not save this product. Fix the highlighted fields and save again.";

function png() {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const size = 96;
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header.set([8, 2], 8);
  const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(size * 3).map((_, i) => [196, 120, 72][i % 3])]);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(Buffer.concat(Array(size).fill(row)))),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const step = (name) => console.log(`- ${name}`);

const kernel = await startKernel(bin, dist);
const browser = await startBrowser().catch(async (err) => {
  await kernel.close();
  throw err;
});
const page = browser.page;
const api = async (method, path, headers, body) => {
  const res = await fetch(`${kernel.origin}/api/v1${path}`, {
    method,
    headers: { "content-type": "application/json", "idempotency-key": randomUUID(), ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const out = await res.json().catch(() => null);
  assert.ok(res.ok, `${method} ${path}: ${res.status} ${JSON.stringify(out?.error)}`);
  return out;
};

let failed = false;
try {
  await run();
  assert.deepEqual(page.problems, []);
  console.log("admin e2e passed");
} catch (err) {
  failed = true;
  console.error(err);
  if (page.problems.length) console.error(page.problems);
} finally {
  await Promise.all([browser.close(), kernel.close()]);
}
process.exit(failed ? 1 : 0);

async function checkLayouts(screen, capture = {}) {
  for (const [name, width, height] of [["desktop", 1280, 900], ["mobile", 375, 812]]) {
    await page.viewport(width, height);
    await page.fits();
    if (capture[name]) await page.shot(shots, `${screen}-${name}`);
  }
  await page.viewport(1280, 900);
}

async function loadFails(pattern, path, message = loadError) {
  await page.intercepting((req) =>
    req.method === "GET" && new URL(req.url).pathname.endsWith(pattern)
      ? { status: 500, body: { error: { code: "internal_error", message: "boom" } } }
      : null,
  );
  await page.goto(path);
  await page.see(message);
  // Other cards on the page may still be loading and move the retry button.
  await until("page settled", async () => !(await page.exists('[role="status"][aria-busy="true"]')));
  if (message !== loadError) await checkLayouts("load-error");
  await page.intercepting(null);
  await page.click("Retry load");
  await page.gone(message);
}

async function run() {
  step("setup");
  await page.goto(`${kernel.origin}/admin/`);
  await page.see("Sign in to admin");
  await page.see("This server still needs first-run setup. Open the setup URL printed at boot.");
  await page.goto(`${kernel.origin}/admin/setup`);
  await page.see("This setup link is missing or expired. Run `ecom setup token` and open the new URL.");
  await page.see("Open the setup URL printed by the server, including the token query.");

  const fillSetup = async () => {
    await page.fill("First name", "Ada");
    await page.fill("Last name", "Owner");
    await page.fill("Email", email);
    await page.fill("Password", "short");
    await page.fill("Confirm password", "other");
    await page.fill("Store name", "Fern Goods");
    await page.choose("#country_code", "United States");
  };
  await page.goto(`${kernel.origin}/admin/setup?token=expired`);
  await fillSetup();
  await page.fill("Password", password);
  await page.fill("Confirm password", password);
  await page.click("Create store");
  await page.see("This setup link is missing or expired. Run `ecom setup token` and open the new URL.");

  await loadFails("/auth/setup/countries", kernel.setupUrl);
  await page.see("Set up this store");
  await fillSetup();
  await page.see("Store currency: USD");
  await checkLayouts("setup");
  await page.click("Create store");
  await page.see("Passwords do not match.");
  await page.fill("Confirm password", "short");
  await page.click("Create store");
  await until("password field error", () => page.exists('#password[aria-invalid="true"]'));
  await page.fill("Password", password);
  await page.fill("Confirm password", password);
  await page.click("Create store");
  await page.see("No products yet");
  const store = (await page.path()).split("/")[2];
  const base = `${kernel.origin}/admin/${store}`;
  await page.see("Create a product with a variant, price, and stock so shoppers can buy it.");
  await checkLayouts("products-empty");
  const stored = await page.eval(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  assert.ok(!stored.includes("eyJ"), "access token leaked into storage");

  // Setup is closed once the owner exists.
  await page.goto(kernel.setupUrl);
  await page.see("No products yet");

  step("sign in");
  await page.click("Sign out");
  await page.see("Sign in to admin");
  await checkLayouts("login");
  await page.goto(`${base}/products/categories`);
  await page.see("Sign in to admin");
  assert.match(await page.path(), /\/admin\/login\?next=/);
  await page.fill("Email", email);
  await page.fill("Password", "wrong-password");
  await page.click("Sign in");
  await page.see("Email or password is incorrect. Try again.");
  await page.fill("Password", password);
  await page.key("Enter");
  await page.see("No categories yet");
  assert.equal(await page.path(), `/admin/${store}/products/categories`);

  step("inventory empty");
  await page.click("Inventory", "nav");
  await page.see("No stock levels yet");
  await page.see("Add a stock level for a variant at a location to start tracking it.");
  await checkLayouts("inventory-empty");
  await page.click("Transfers", "nav");
  await page.see("No transfers yet");
  await page.click("Create transfer");
  await page.see("Add another stock location before creating a transfer.");
  await checkLayouts("transfers-empty");
  await page.click("Close form");
  await page.gone("Add another stock location before creating a transfer.");
  await page.click("Categories", "nav");
  await page.see("No categories yet");

  step("categories");
  await checkLayouts("categories-empty");
  await page.click("Create category");
  await until("?new", async () => (await page.path()).endsWith("?new"));
  await page.fill("Category name", "Kitchen");
  await page.click("Create category", "form");
  await page.see("Kitchen");
  await page.gone("Category name");
  await page.click("Create category");
  await page.fill("Category name", "Mugs");
  await page.choose("#category-parent", "Kitchen");
  await checkLayouts("category-form");
  await page.click("Create category", "form");
  await page.see("Mugs");

  step("option types");
  await page.click("Options");
  await page.see("No option types yet");
  await page.click("Create option type");
  await page.fill("Option name", "Size");
  await page.fill("Value 1", "S");
  await page.click("Add value");
  await page.fill("Value 2", "M");
  await checkLayouts("option-form");
  await page.click("Create option type", "form");
  await page.see("S, M");
  await page.click("Edit option type");
  await page.click("Add value");
  await page.fill("Value 3", "S");
  await page.click("Save option type");
  await page.see("Each value must be different.");
  await page.click("Close form");
  await page.click("Edit option type");
  await page.fill("Value 2", "Medium");
  await page.click("Add value");
  await page.fill("Value 3", "L");
  await page.click("Save option type");
  await page.see("S, Medium, L");

  step("create product");
  await checkLayouts("options");

  await page.click("Categories", "nav");
  await page.see("Mugs");
  await checkLayouts("categories");
  await page.click("Products", "nav");
  await page.click("Create product", "main");
  await until("editor", () => page.exists("#name"));
  assert.equal(await page.disabled("Activate product"), true);
  await page.see("Shoppers see a product only after it is active, published to the shop channel, and at least one live variant has a base price.");
  await page.click("Save product");
  await page.see(saveError);
  await page.see("Enter a product name.");
  await page.fill("#name", "Stoneware Mug");
  await page.fill("#description", "Hand-thrown mug.\nDishwasher safe.");
  await page.fill("#slug", "stoneware-mug");
  await page.fill("#sku-0", "MUG-01");
  await page.click("Mugs");
  await checkLayouts("product-new");
  await page.click("Save product");
  await until("editor route", async () => /products\/[0-9a-f-]{36}$/.test(await page.path()));
  await until("saved editor", async () => (await page.value("#sku-0")) === "MUG-01");
  const productPath = await page.path();

  step("price and stock");
  assert.equal(await page.disabled("Activate product"), true);
  await page.see("Out of stock");
  await page.fill("#price-0", "abc");
  await page.click("Save product");
  await page.see("Enter an amount such as 12.50.");
  await page.fill("#price-0", "18.00");
  await page.fill("#stock-0", "12");
  await page.click("Save product");
  await page.see("Product saved.");
  assert.equal(await page.disabled("Activate product"), false);

  step("variants");
  await page.click("Size", 'section[aria-label="Options and variants"]');
  await page.click("Generate variants");
  await until("three variants", () => page.exists("#stock-2"));
  await page.fill("#sku-1", "MUG-01");
  await page.click("Save product");
  await until("sku field error", () => page.exists('#sku-1[aria-invalid="true"]'));
  await page.fill("#sku-1", "MUG-02");
  await page.fill("#sku-2", "MUG-03");
  await page.click("Save product");
  await page.see("Product saved.");
  await page.reload();
  await page.see("Size: Medium");
  assert.equal(await page.eval(() => document.querySelector('select[id^="option-1-"]').selectedOptions[0].text), "Medium");

  step("media");
  const image = join(kernel.dir, "mug.png");
  writeFileSync(image, png());
  await page.click("Upload image");
  await page.see("Choose an image to upload.");
  const text = join(kernel.dir, "notes.png");
  writeFileSync(text, "not an image");
  await page.upload("#media-file", text);
  await page.click("Upload image");
  await page.see("Choose a PNG, JPEG, GIF or WebP image.");
  await page.upload("#media-file", image);
  await page.fill("#media-alt", "Orange glaze");
  await page.click("Upload image");
  await page.see("Image added.");
  await until("image loads", () =>
    page.eval(() => {
      const img = document.querySelector(".media img");
      return img && img.complete && img.naturalWidth > 0 && img.alt === "Orange glaze";
    }),
  );

  step("activate");
  await page.click("Activate product");
  await page.see("Product status updated.");
  assert.equal(await page.eval(() => document.querySelector('section[aria-label="Status"] .eu-badge').innerText), "active");
  await checkLayouts("product-editor", { desktop: true });

  step("product list and search");
  await page.click("Back to products");
  await page.see("Stoneware Mug");
  await page.see("USD 18");
  await page.fill("#search", "nothing");
  await page.click("Search products");
  await page.see("No products match this search");
  await page.fill("#search", "mug-02");
  await page.key("Enter");
  await page.see("Stoneware Mug");
  await page.fill("#search", "");
  await page.key("Enter");
  await page.see("Stoneware Mug");
  await checkLayouts("products", { mobile: true });

  step("delete product");
  await page.click("Create product");
  await page.fill("#name", "Spare cup");
  await page.fill("#slug", "stoneware-mug");
  await page.click("Save product");
  await until("slug conflict", () => page.exists('#slug[aria-invalid="true"]'));
  await page.fill("#slug", "");
  await page.fill("#price-0", "4");
  await page.click("Size", 'section[aria-label="Options and variants"]');
  await page.click("Generate variants");
  await until("spare variants", () => page.exists("#sku-2"));
  await page.fill("#sku-1", "MUG-02");
  await page.click("Save product");
  await page.see("This product was created, but some changes were not saved.");
  assert.match(await page.eval(() => [...document.querySelectorAll("a")].find((a) => a.innerText === "Open saved product").pathname), /products\/[0-9a-f-]{36}$/);
  await page.click("Remove variant", "li.variant:nth-child(2)");
  await page.click("Remove variant", "li.variant:nth-child(2)");
  await page.click("Save product");
  await until("spare editor", async () => /products\/[0-9a-f-]{36}$/.test(await page.path()));
  await page.click("Archive product");
  await until("archived", () => page.eval(() => document.querySelector('section[aria-label="Status"] .eu-badge')?.innerText === "archived"));
  await page.click("Delete product");
  await page.see("This removes the product from the catalog. Existing orders keep their line snapshots.");
  await page.key("Escape");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await page.settled();
  await page.click("Delete product");
  await page.click("Delete product", "dialog[open]");
  await page.see("USD 18");
  await page.gone("Spare cup");

  step("catalog load errors");
  await loadFails("/products", `${base}/products`);
  await loadFails("/categories", `${base}/products/categories`);
  await loadFails("/option_types", `${base}/products/options`);
  await loadFails(productPath.slice(productPath.indexOf("/products")), `${kernel.origin}${productPath}`);

  step("many option combinations");
  const values = (prefix, n) => Array.from({ length: n }, (_, i) => ({ id: `${prefix}${i}`, name: `${prefix}${i}`, label: `${prefix}${i}` }));
  await page.rewriting((req, body) => (req.url.endsWith("/option_types")
    ? { data: [{ id: "wide", label: "Wide", values: values("w", 16) }, { id: "tall", label: "Tall", values: values("t", 16) }] }
    : null));
  await page.goto(`${base}/products/new`);
  await page.click("Wide");
  await page.click("Tall");
  await page.click("Generate variants");
  await page.see("This creates up to 256 variants.");
  await page.click("Keep current variants", "dialog[open]");
  assert.equal(await page.exists("#sku-1"), false);
  await page.rewriting(null);

  step("an older search cannot replace a newer one");
  await page.goto(`${base}/products`);
  await page.see("Stoneware Mug");
  await page.rewriting(async (req) => {
    if (req.url.includes("slow")) await new Promise((done) => setTimeout(done, 800));
    return null;
  });
  await page.fill("#search", "slow");
  await page.click("Search products");
  await page.fill("#search", "mug");
  await page.click("Search products");
  await page.see("Stoneware Mug");
  await new Promise((done) => setTimeout(done, 1100));
  assert.ok((await page.text()).includes("Stoneware Mug"));
  await page.rewriting(null);

  step("long unbroken text");
  const long = "SKU-" + "X".repeat(60);
  await page.rewriting((req, body) => {
    if (/\/products\/[0-9a-f-]{36}$/.test(req.url)) return { ...body, name: long, variants: body.variants.map((v) => ({ ...v, sku: long })) };
    if (req.url.endsWith("/option_types") || req.url.endsWith("/categories")) return { data: body.data.map((o) => ({ ...o, label: long, name: long })) };
    return null;
  });
  await page.goto(`${kernel.origin}${productPath}`);
  await page.see(long);
  await checkLayouts("long-product");
  for (const width of [375, 768, 1100]) {
    await page.viewport(width, 800);
    const spill = await page.eval(() => [...document.querySelectorAll(".eu-card")].some((c) => c.scrollWidth > c.clientWidth + 1));
    assert.equal(spill, false, `content spills out of a card at ${width}px`);
  }
  await page.viewport(1280, 900);
  await page.goto(`${base}/products/options`);
  await page.see(long);
  await page.click("Edit option type");
  await checkLayouts("long-options");
  await page.goto(`${base}/products/categories?new`);
  await page.see(long);
  await checkLayouts("long-categories");
  await page.rewriting(null);

  step("orders empty");
  await page.click("Orders", "nav");
  await page.see("No orders yet");
  await page.see("Orders appear here after a shopper completes checkout.");
  await checkLayouts("orders-empty");

  step("order detail");
  const shopper = { "x-ecom-api-key": kernel.cli("api-keys", "create", "--name", "x", "--kind", "publishable", "--server-side") };
  const listed = await api("GET", "/store/products", shopper);
  const mug = listed.data.find((p) => p.name === "Stoneware Mug");
  const cart = await api("POST", "/store/carts", shopper, {});
  const guest = { ...shopper, "x-ecom-cart-token": cart.token };
  const cartPath = `/store/carts/${cart.id}`;
  await api("POST", `${cartPath}/items`, guest, { variant_id: mug.default_variant_id, quantity: 2 });
  const delivery = await api("GET", "/store/delivery_methods", guest);
  await api("PATCH", cartPath, guest, {
    email: "shopper@example.com",
    delivery_method_id: delivery.data[0].id,
    shipping_address: {
      first_name: "Grace", last_name: "Buyer", address1: "1 Main", address2: "Unit 4",
      city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US",
    },
  });
  const methods = await api("GET", `${cartPath}/payment_methods`, guest);
  await api("POST", `${cartPath}/payments`, guest, { payment_method_id: methods.data[0].id });
  const ready = await api("GET", cartPath, guest);
  const done = await api("POST", `${cartPath}/complete`, guest, { expected_total: ready.total });
  const order = done.order;
  const orderUrl = `${base}/orders/${order.id}`;

  await page.reload();
  await page.see(order.number);
  await page.see("shopper@example.com");
  await checkLayouts("orders");
  await page.click(order.number);
  await page.see("Pay later");
  await page.see("Stoneware Mug");
  await page.see("2 items");
  await page.see("Subtotal");
  await checkLayouts("order", { desktop: true, mobile: true });
  await page.click("Copy order number");
  await page.see("Copied");

  await inventory({ store, base, productPath, order, shopper });
  await page.goto(orderUrl);
  await page.see("Pay later");

  step("payments in flight");
  const processing = (unknown) => (req, body) => {
    if (req.url.endsWith("/orders")) return { data: body.data.map((o) => ({ ...o, status: "draft", payment_status: "processing", completed_at: null })) };
    if (req.url.endsWith(`/orders/${order.id}`)) return { ...body, status: "draft", payment_status: "processing", completed_at: null };
    if (req.url.endsWith("/payments")) return { ...body, data: body.data.map((p) => ({ ...p, status: "processing", outcome_unknown: unknown, can_capture: false, can_void: false })) };
    return null;
  };
  await page.rewriting(processing(false));
  await page.goto(`${base}/orders`);
  await page.see("In progress");
  await page.click(order.number);
  await page.see("Payment is still being confirmed.");
  assert.equal(await page.disabled("Cancel order"), undefined);
  assert.equal(await page.disabled("Capture payment"), undefined);
  assert.equal(await page.disabled("Void payment"), undefined);
  await page.rewriting(processing(true));
  await page.reload();
  await page.see("Payment outcome is unknown.");

  step("permissions");
  page.requests.length = 0;
  await page.rewriting((req, body) => (req.url.endsWith("/me") ? { ...body, permissions: ["read_orders", "read_products", "read_categories"] } : null));
  await page.reload();
  await page.see("Stoneware Mug");
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.endsWith("/payments")), false);
  assert.equal(page.requests.some((r) => r.url.endsWith("/fulfillments")), false);
  assert.equal(page.requests.some((r) => r.url.endsWith("/refunds")), false);
  assert.equal(page.requests.some((r) => r.url.endsWith("/returns")), true);
  assert.equal(await page.disabled("Cancel order"), undefined);
  await page.goto(`${kernel.origin}${productPath}`);
  await until("read-only editor", () => page.eval(() => document.querySelector("#name")?.disabled));
  assert.equal(await page.disabled("Save product"), undefined);
  await page.rewriting((req, body) => (req.url.endsWith("/me") ? { ...body, permissions: ["read_orders"] } : null));
  await page.goto(`${base}/orders`);
  await page.see(order.number);
  assert.equal(await page.eval(() => document.querySelector("nav").innerText.trim()), "Orders");
  await page.rewriting(null);

  step("store picker");
  await page.eval(() => localStorage.clear());
  await page.rewriting((req, body) => (req.url.endsWith("/auth/refresh")
    ? { ...body, stores: [...body.stores, { id: "00000000-0000-7000-8000-000000000000", name: "Outlet" }] }
    : null));
  await page.goto(`${kernel.origin}/admin/`);
  await page.see("Choose a store");
  await page.see("Outlet");
  await checkLayouts("stores");
  await page.click("Fern Goods");
  await page.see("Stoneware Mug");
  await page.click("Switch store");
  await page.see("Choose a store");
  await page.rewriting(null);

  step("mobile navigation");
  await page.goto(`${base}/products`);
  await page.see("Stoneware Mug");
  await page.viewport(375, 812);
  await page.click("Open menu");
  await page.click("Orders", "nav");
  await page.see(order.number);
  await page.viewport(1280, 900);

  step("order load errors");
  await loadFails("/orders", `${base}/orders`);
  await loadFails(`/orders/${order.id}`, orderUrl);
  await loadFails("/payments", orderUrl);
  await page.see("Pay later");

  step("cancel order");
  await page.rewriting((req, body) => {
    const text = "x".repeat(70);
    if (req.url.endsWith(`/orders/${order.id}`)) return { ...body, email: `${text}@example.com`, number: text, items: body.items.map((i) => ({ ...i, name: text, sku: text })) };
    if (req.url.endsWith("/payments")) return { ...body, data: body.data.map((p) => ({ ...p, payment_method: { ...p.payment_method, name: text } })) };
    if (req.url.endsWith("/fulfillments")) return { ...body, data: body.data.map((f) => ({ ...f, number: text, stock_location_name: text, delivery_method_name: text, tracking_number: text, carrier: text, items: f.items.map((i) => ({ ...i, name: text })) })) };
    return null;
  });
  await page.reload();
  await page.see("x".repeat(70));
  await checkLayouts("long-order");
  await page.rewriting(null);
  await page.reload();
  await page.see("Pay later");

  await page.click("Cancel order");
  await page.see("This cancels the order and releases reserved stock. The shopper cannot undo this from the storefront.");
  await page.click("Keep order", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await page.click("Cancel order");
  const releasePayments = await hold("/payments");
  await page.click("Cancel order", "dialog[open]");
  await releasePayments.held();
  assert.ok(await page.eval(() => document.querySelector('section[aria-label="Payment"]').innerText.includes("Pay later")), "payments stay while reloading");
  assert.equal(await page.exists('section[aria-label="Payment"] [role="status"][aria-busy="true"]'), false);
  await releasePayments();
  await page.see("canceled");
  await until("payment voided", () => page.eval(() => document.querySelector('section[aria-label="Payment"]')?.innerText.includes("void")));
  assert.equal(await page.disabled("Cancel order"), undefined);
  await until("fulfillment canceled", () => page.eval(() => document.querySelector('section[aria-label="Fulfillment"]')?.innerText.includes("canceled")));
  assert.equal(await page.disabled("Fulfill items"), undefined);

  await storeSettings({ store, base });
  await deliverySettings({ store, base });
  const shipped = await fulfillment({ store, base, shopper, variant: mug.default_variant_id, method: delivery.data[0].id });
  await payments({ store, base, orders: shipped });
  await paymentMethods({ store, base, shopper, variant: mug.default_variant_id, method: delivery.data[0].id });
  await pricing({ store, base, shopper, variant: mug.default_variant_id, method: delivery.data[0].id, productPath });
  await webhooks({ store, base });
  await customers({ store, base, shopper, variant: mug.default_variant_id, method: delivery.data[0].id });
  await b2b({ store, base });
  await digitalGoods({ store, base, shopper });
  await pickup({ store, base, shopper });
  await loyalty({ store, base, shopper });
  await returnsFlow({ store, base, shopper });
  await csvImportExport({ store, base });
  await pluginsFlow({ store, base });

  step("reload restore and sign out");
  await page.goto(orderUrl);
  await page.see("canceled");
  assert.equal(await page.path(), `/admin/${store}/orders/${order.id}`);
  await page.click("Sign out");
  await page.see("Sign in to admin");
  await page.goto(orderUrl);
  await page.see("Sign in to admin");

  await eurListPrice();
}

async function inventory({ store, base, productPath, order, shopper }) {
  const session = await api("POST", "/admin/auth/login", {}, { email, password });
  const staff = { authorization: `Bearer ${session.access_token}`, "x-ecom-store-id": store };
  const home = (await api("GET", "/admin/stock_locations", staff)).data[0];
  const outlet = await api("POST", "/admin/stock_locations", staff, { name: "Outlet" });
  const levels = async () => (await api("GET", "/admin/stock_levels", staff)).data;
  const levelOf = async (sku, at) => (await levels()).find((l) => l.variant_sku === sku && l.stock_location_id === at.id);
  const main = await levelOf("MUG-01", home);
  const counter = (label) => page.eval((label) => [...document.querySelectorAll(".counters > div")].find((d) => d.querySelector("dt").innerText === label)?.querySelector("dd").innerText, label);
  const status = (want) => until(`status ${want}`, () => page.eval((want) => document.querySelector(".page-header .eu-badge")?.innerText === want, want));
  const variant = "Stoneware Mug (Size: S)\nMUG-01";
  const focused = (id) => until(`focus on ${id}`, () => page.eval((id) => document.activeElement?.id === id, id));

  step("inventory list");
  await page.goto(`${kernel.origin}${productPath}`);
  await until("tax options", () => page.exists("#tax-category"));
  await page.click("Manage stock in inventory");
  await until("inventory", () => page.exists("#search"));
  await page.see("MUG-01");
  await checkLayouts("inventory", { desktop: true, mobile: true });
  await page.fill("#search", "nothing");
  await page.click("Search stock");
  await page.see("No matches for this search");
  await page.fill("#search", "MUG-01");
  await page.key("Enter");
  await page.see("MUG-01");
  await page.choose("#location-filter", "Outlet");
  await page.see("No matches for this search");
  await page.choose("#location-filter", "All locations");
  await page.see("MUG-01");
  await page.fill("#search", "");
  await page.key("Enter");

  step("add stock level");
  await page.click("Add stock level");
  await page.see("Choose a variant and a location, then enter how many units are on hand.");
  await page.click("Add stock level", "form");
  await page.see("Choose a variant.");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/variants") && !req.url.includes("cursor=")
    ? { data: body.data.slice(0, 1), meta: { next_cursor: body.data[0].id, has_more: true } }
    : null));
  await page.fill("#level-variant", "Stoneware");
  await page.click("Next page", 'form[aria-label="Add stock level"]');
  await until("later matches", () => page.eval(() => document.querySelector(".picks")?.innerText.includes("MUG-02")));
  await page.fill("#level-variant", "MUG-01");
  await until("first page again", () => page.eval(() => document.querySelector(".picks")?.innerText.includes("MUG-01")));
  await page.rewriting(null);
  await page.click(variant);
  await focused("level-count");
  await page.choose("#level-location", home.name);
  await page.fill("#level-count", "3");
  await page.click("Add stock level", "form");
  await page.see("This variant already has stock at that location. Open it to adjust stock.");
  await checkLayouts("add-level");
  await page.choose("#level-location", "Outlet");
  await page.click("Add stock level", "form");
  await page.see("Stock level saved.");
  assert.equal((await levelOf("MUG-01", outlet)).count_on_hand, 3);

  step("stock level detail");
  const cart = await api("POST", "/store/carts", shopper, {});
  const guest = { ...shopper, "x-ecom-cart-token": cart.token };
  await api("POST", `/store/carts/${cart.id}/items`, guest, { variant_id: main.variant_id, quantity: 1 });
  await api("PATCH", `/store/carts/${cart.id}`, guest, { email: "holder@example.com" });
  const levelUrl = `${base}/inventory?level=${main.id}`;
  await page.goto(levelUrl);
  await page.see("Copy cart ID");
  await page.see("Unreserved");
  await page.see(order.number);
  await page.see("Allocated");
  await checkLayouts("stock-level", { desktop: true, mobile: true });
  await page.click("Adjust stock");
  await page.see("Enter the change or the counted units. Each change is added to the movement ledger.");
  await page.fill("#stock-amount", "-100");
  await page.see("On hand goes from 12 to -88.");
  await page.fill("#stock-reason", "damaged");
  await page.click("Adjust stock", "form");
  await page.see("On-hand stock cannot go below zero. Enter a smaller reduction.");
  await checkLayouts("stock-change");
  await page.fill("#stock-amount", "3");
  await page.see("On hand goes from 12 to 15.");
  await page.fill("#stock-reason", "found in back room");
  await page.click("Adjust stock", "form");
  await page.see("Stock level saved.");
  await until("adjusted", async () => (await counter("On hand")) === "15");
  await page.see("found in back room");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/stock_movements") && !req.url.includes("cursor=")
    ? { ...body, meta: { next_cursor: body.data[0].id, has_more: true } }
    : null));
  await page.reload();
  const ledger = 'section[aria-label="Movement ledger"]';
  await page.click("Next page", ledger);
  await page.see("First page");
  await page.click("Adjust stock");
  await page.click("Record recount");
  await page.fill("#stock-amount", "14");
  await page.see("On hand goes from 15 to 14.");
  await page.click("Record recount", "form .actions");
  await until("recounted", async () => (await counter("On hand")) === "14");
  await page.see("recount");
  await page.gone("First page");
  await page.rewriting(null);

  step("create transfer");
  await page.click("Create transfer");
  await page.see("Choose where this stock goes. The selected variant is added to the transfer.");
  assert.equal(await page.value("#transfer-source"), home.id);
  assert.equal(await page.value("#transfer-destination"), outlet.id);
  await page.choose("#transfer-destination", home.name);
  await page.click("Create transfer", "form");
  await page.see("Choose two different locations.");
  await page.choose("#transfer-destination", "Outlet");
  await checkLayouts("create-transfer");
  await page.click("Create transfer", "form");
  await page.see("This transfer has not moved any stock yet");
  await page.see("Transfer saved.");
  await until("created flag dropped", async () => !(await page.path()).includes("?"));
  const item = `#item-${main.variant_id}`;
  assert.equal(await page.value(item), "1");
  await page.fill("#transfer-variant", "MUG-01");
  await page.click(variant);
  await page.see("This variant is already on the transfer. Change its quantity instead.");
  await page.fill("#transfer-variant", "MUG-02");
  await page.click("Stoneware Mug (Size: Medium)\nMUG-02");
  await until("second item", () => page.eval(() => document.querySelectorAll("li.variant").length === 2));
  await until("focus on new item", () => page.eval(() => document.activeElement?.closest("li.variant") === document.querySelectorAll("li.variant")[1]));
  await page.click("Remove item Stoneware Mug (Size: Medium)");
  await until("one item", () => page.eval(() => document.querySelectorAll("li.variant").length === 1));
  await page.fill(item, "0");
  await page.click("Save transfer items");
  await page.see("Enter a whole number of one or more.");
  await page.fill(item, "40");
  await page.click("Save transfer items");
  await page.see("Transfer saved.");
  await page.fill(item, "50");
  await page.click("Mark in transit");
  await page.see("The source location does not have enough stock. Lower the quantity or add stock there.");
  await page.see("0 / 50");
  await checkLayouts("transfer-draft", { desktop: true });

  step("ship and receive transfer");
  await page.fill(item, "4");
  await page.click("Mark in transit");
  await status("in_transit");
  assert.equal((await levelOf("MUG-01", home)).count_on_hand, 10);
  await page.click("Receive transfer");
  await page.see("Enter how many units arrived for each item.");
  const receive = 'input[id^="receive-"]';
  assert.equal(await page.value(receive), "4");
  await checkLayouts("receive-transfer", { mobile: true });
  await page.fill(receive, "40");
  await page.see("This is more than is outstanding.");
  await page.fill(receive, "1");
  await page.gone("This is more than is outstanding.");
  await page.click("Receive transfer", "form");
  await status("partially_received");
  await page.click("Receive transfer");
  await until("outstanding", async () => (await page.value(receive)) === "3");
  await page.click("Receive transfer", "form");
  await status("received");
  assert.equal((await levelOf("MUG-01", outlet)).count_on_hand, 7);
  assert.ok(!(await page.text()).includes("Outstanding"));
  const doneUrl = `${kernel.origin}${await page.path()}`;

  step("cancel and delete transfers");
  const draft = () => api("POST", "/admin/stock_transfers", staff, {
    source_location_id: home.id, destination_location_id: outlet.id,
    items: [{ variant_id: main.variant_id, quantity_shipped: 2 }],
  });
  const moving = await draft();
  await api("POST", `/admin/stock_transfers/${moving.id}/mark_in_transit`, staff, {});
  await page.goto(`${base}/transfers/${moving.id}`);
  await page.click("Cancel transfer");
  await page.see("Choose what happens to the units still in transit.");
  await page.click("Cancel transfer", "form");
  await until("outcome error", () => page.exists("#on-in-transit-error"));
  await page.click("Restock at source");
  await checkLayouts("cancel-transfer");
  await page.click("Cancel transfer", "form");
  await page.see("Stock still in transit will be restocked at the source. This cannot be undone.");
  await page.click("Keep transfer", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await page.click("Cancel transfer", "form");
  await page.click("Cancel transfer", "dialog[open]");
  await status("canceled");
  assert.equal((await levelOf("MUG-01", home)).count_on_hand, 10);

  const raced = await draft();
  await api("POST", `/admin/stock_transfers/${raced.id}/mark_in_transit`, staff, {});
  await page.goto(`${base}/transfers/${raced.id}`);
  await status("in_transit");
  await api("POST", `/admin/stock_transfers/${raced.id}/cancel`, staff, { on_in_transit: "restock" });
  await page.click("Receive transfer");
  await status("canceled");
  await page.see("This transfer has already been closed.");
  assert.equal(await page.exists(receive), false);

  const spare = await draft();
  await page.goto(`${base}/transfers/${spare.id}`);
  await page.click("Delete transfer");
  await page.see("This draft transfer and its items will be deleted.");
  await page.click("Delete transfer", "dialog[open]");
  await page.see("Transfer deleted.");
  await until("deleted flag dropped", async () => !(await page.path()).includes("?"));
  await page.see(moving.number);
  await checkLayouts("transfers");

  step("inventory ledger and removal");
  await page.goto(levelUrl);
  await page.see("Shipped");
  await page.see("Received");
  const atOutlet = await levelOf("MUG-01", outlet);
  await page.goto(`${base}/inventory?level=${atOutlet.id}`);
  await page.see("No active reservations");
  await page.click("Remove stock level");
  await page.see("Removing this stock level stops tracking this variant here and releases its reservations.");
  await page.click("Remove stock level", "dialog[open]");
  await page.see("Stock level removed.");
  assert.equal(await levelOf("MUG-01", outlet), undefined);

  step("inventory permissions and errors");
  page.requests.length = 0;
  await page.rewriting((req, body) => (req.url.endsWith("/me") ? { ...body, permissions: ["read_stock", "write_stock"] } : null));
  await page.goto(`${base}/inventory`);
  await page.see("MUG-01");
  assert.ok(!(await page.text()).includes("Add stock level"));
  await page.goto(`${base}/inventory?new`);
  await page.see("Searching variants needs permission to read products.");
  assert.equal(page.requests.some((r) => r.url.includes("/variants")), false);
  await page.rewriting((req, body) => (req.url.endsWith("/me") ? { ...body, permissions: ["read_stock"] } : null));
  await page.goto(levelUrl);
  await page.see("Movement ledger");
  assert.equal(await page.disabled("Adjust stock"), undefined);
  assert.equal(await page.disabled("Remove stock level"), undefined);
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/stock_levels") && !req.url.includes("cursor=")
    ? { ...body, meta: { next_cursor: body.data[0].id, has_more: true } }
    : null));
  await page.goto(`${base}/inventory`);
  await page.click("Next page");
  await page.gone("MUG-01");
  await page.click("First page");
  await page.see("MUG-01");
  await page.rewriting(null);
  await loadFails("/stock_levels", `${base}/inventory`, "Could not load stock levels. Retry, or sign in again if your session expired.");
  await loadFails(`/stock_levels/${main.id}`, levelUrl, "Could not load this stock level. Retry, or return to inventory.");
  await loadFails("/stock_movements", levelUrl, "Could not load the movement ledger. Retry to see recent changes.");
  await loadFails("/stock_reservations", levelUrl, "Could not load reservations. Retry to see held units.");
  await loadFails("/stock_transfers", `${base}/transfers`, "Could not load transfers. Retry, or sign in again if your session expired.");
  await loadFails(`/stock_transfers/${moving.id}`, `${base}/transfers/${moving.id}`, "Could not load this transfer. Retry, or return to transfers.");
  await page.goto(`${base}/transfers/00000000-0000-7000-8000-000000000000`);
  await page.see("This page does not exist.");
  await page.goto(doneUrl);
  await status("received");
}

async function staffHeaders(store) {
  const session = await api("POST", "/admin/auth/login", {}, { email, password });
  return { authorization: `Bearer ${session.access_token}`, "x-ecom-store-id": store };
}

function accents() {
  return page.eval(() => [...document.querySelectorAll('main .eu-button[data-variant="default"]')].filter((b) => b.getClientRects().length).length);
}

// Holds the next GET response for `suffix` until the returned release runs.
async function hold(suffix) {
  let open;
  const gate = new Promise((done) => (open = done));
  let caught = false;
  await page.rewriting(async (req) => {
    if (req.method === "GET" && new URL(req.url).pathname.endsWith(suffix)) {
      caught = true;
      await gate;
    }
    return null;
  });
  const release = async () => {
    open();
    await page.settled();
    await page.rewriting(null);
  };
  release.held = () => until(`held ${suffix}`, () => caught);
  return release;
}

function as(permissions) {
  return page.rewriting((req, body) => (req.url.endsWith("/me") ? { ...body, permissions } : null));
}

async function storeSettings({ store, base }) {
  const staff = await staffHeaders(store);
  const url = `${base}/settings/store`;
  const shown = async () => api("GET", "/admin/store", staff);

  step("settings index and sidebar");
  await page.goto(`${base}/products`);
  await until("admin navigation", async () =>
    (await page.eval(() => document.querySelectorAll("nav a").length)) > 0,
  );
  const nav = await page.eval(() =>
    [...document.querySelectorAll("nav a")].map((a) => a.innerText.trim()).filter(Boolean),
  );
  assert.deepEqual(nav.filter((label, i, all) => all.indexOf(label) === i), [
    "Products",
    "Catalogs",
    "Price lists",
    "Categories",
    "Options",
    "Orders",
    "Inventory",
    "Transfers",
    "Customers",
    "Customer groups",
    "Companies",
    "Loyalty",
    "Gift cards",
    "Store credit",
    "Promotions",
    "Settings",
  ]);
  await page.click("Settings", "nav");
  for (const text of ["Store", "Selling", "Payments", "Taxes", "Shipping", "Delivery", "Stock locations", "Developer", "Webhooks", "Imports and exports"]) {
    await page.see(text);
  }
  await checkLayouts("settings-index", { desktop: true, mobile: true });
  await page.click("Store", "main");
  await page.see("Set your store name, time zone, and storefront address.");
  await until("store name", async () => (await page.value("#store-name")) === "Fern Goods");
  assert.equal(await accents(), 1);
  await checkLayouts("store-settings", { desktop: true, mobile: true });

  await page.fill("#store-hold", "0");
  await page.fill("#store-return", "-1");
  await page.click("Save store settings");
  await page.see("Could not save store settings. Fix the highlighted fields and save again.");
  await until("hold error", () => page.exists('#store-hold[aria-invalid="true"]'));
  await checkLayouts("store-settings-error", { mobile: true });

  await page.fill("#store-name", "Fern Goods");
  await page.fill("#store-timezone", "UTC");
  await page.fill("#store-storefront", "https://shop.example");
  await page.fill("#store-sender", "hello@example.com");
  await page.fill("#store-support", "help@example.com");
  await page.fill("#store-hold", "12");
  await page.fill("#store-return", "");
  const emails = await page.eval(() => document.querySelector('input[type="checkbox"]')?.checked);
  if (emails) await page.click("Send customer emails");
  await page.click("Save store settings");
  await page.see("Store settings saved.");
  const saved = await shown();
  assert.equal(saved.storefront_url, "https://shop.example");
  assert.equal(saved.sender_email, "hello@example.com");
  assert.equal(saved.support_email, "help@example.com");
  assert.equal(saved.reservation_hold_minutes, 12);
  assert.equal(saved.send_customer_emails, false);
  const markets = await api("GET", "/admin/markets", staff);
  assert.equal(markets.data.find((m) => m.is_default).return_window_days, null);
  await checkLayouts("store-settings-saved", { desktop: true });

  await page.fill("#store-storefront", "HTTPS://Shop.Example");
  await page.click("Save store settings");
  await page.see("Store settings saved.");
  await page.reload();
  await until("uppercase url saved", async () => (await page.value("#store-storefront")) === "https://shop.example");
  await checkLayouts("store-settings-https", { desktop: true, mobile: true });

  await page.fill("#store-storefront", "");
  await page.fill("#store-sender", "");
  await page.fill("#store-support", "");
  await page.click("Save store settings");
  await page.see("Store settings saved.");
  await page.reload();
  await until("cleared storefront", async () => (await page.value("#store-storefront")) === "");
  assert.equal(await page.value("#store-sender"), "");
  assert.equal(await page.value("#store-support"), "");
  const cleared = await shown();
  assert.equal(cleared.storefront_url, null);
  assert.equal(cleared.sender_email, null);
  assert.equal(cleared.support_email, null);
  await checkLayouts("store-settings-cleared", { desktop: true, mobile: true });

  await page.fill("#store-storefront", "https://shop.example");
  await page.fill("#store-sender", "hello@example.com");
  await page.fill("#store-support", "help@example.com");
  await page.click("Save store settings");
  await page.see("Store settings saved.");

  const current = await shown();
  await api("PATCH", "/admin/store", staff, { name: "Fern Goods", lock_version: current.lock_version });
  await page.fill("#store-hold", "15");
  await page.click("Save store settings");
  await page.see("Someone else changed these settings. Reload the page and apply your change again.");
  await checkLayouts("store-settings-stale", { desktop: true, mobile: true });

  await page.goto(url);
  await page.see("Save store settings");
  await loadFails("/store", url, "Could not load store settings. Retry, or sign in again if your session expired.");
  await page.see("Save store settings");
  await checkLayouts("store-settings-load-error", { mobile: true });

  await page.click("Back to settings");
  await until("settings", async () => (await page.path()).endsWith("/settings"));

  await as(["read_settings"]);
  await page.goto(url);
  await page.see("Fern Goods");
  await page.settled();
  assert.equal(await page.exists("#store-name"), false);
  assert.equal((await page.text()).includes("Save store settings"), false);
  await checkLayouts("store-settings-read-only");
  await as(["read_stock"]);
  await page.goto(`${base}/settings`);
  await page.see("Stock locations");
  assert.equal((await page.text()).includes("Payments"), false);
  await checkLayouts("settings-stock-only", { mobile: true });
  await page.rewriting(null);
  await page.goto(`${base}/products`);
  await page.see("Products");

  const restore = await shown();
  await api("PATCH", "/admin/store", staff, {
    storefront_url: "https://shop.example",
    sender_email: "hello@example.com",
    support_email: "help@example.com",
    send_customer_emails: true,
    reservation_hold_minutes: 10,
    lock_version: restore.lock_version,
  });
  const market = (await api("GET", "/admin/markets", staff)).data.find((m) => m.is_default);
  await api("PATCH", `/admin/markets/${market.id}`, staff, { return_window_days: 30 });
}

async function deliverySettings({ store, base }) {
  const staff = await staffHeaders(store);
  const url = `${base}/settings/delivery`;
  const zones = async () => (await api("GET", "/admin/delivery_zones", staff)).data;
  const methods = async () => (await api("GET", "/admin/delivery_methods", staff)).data;

  step("delivery settings");
  await page.click("Settings", "nav");
  await page.see("Store");
  await page.see("Shipping");
  await checkLayouts("settings");
  await page.click("Delivery", "main");
  await page.see("No delivery zones yet");
  await page.see("Digital items are delivered by download link after payment.");
  assert.equal(await accents(), 1);
  await checkLayouts("delivery-empty");

  await page.click("Create delivery zone");
  await page.see("Name the zone and list the country codes it covers.");
  await page.click("Create delivery zone", "form");
  await page.see("Could not save this delivery zone. Fix the highlighted fields and save again.");
  await page.fill("#zone-name", "North America");
  await page.fill("#zone-members", "USA");
  await page.click("Create delivery zone", "form");
  await until("members error", () => page.exists('#zone-members[aria-invalid="true"]'));
  await checkLayouts("zone-form");
  await page.fill("#zone-members", "us, ca");
  await page.click("Create delivery zone", "form");
  await page.see("Delivery zone saved.");
  await page.see("CA, US");
  assert.equal(await page.path(), `/admin/${store}/settings/delivery`);
  const [zone] = await zones();

  await page.click("Create delivery zone");
  await page.gone("Delivery zone saved.");
  await page.fill("#zone-name", "north america");
  await page.fill("#zone-members", "MX");
  await page.click("Create delivery zone", "form");
  await page.see("That name is already in use. Choose another name.");
  await page.click("Close form");
  await page.click("North America");
  await until("zone editor", async () => (await page.value("#zone-members")) === "CA, US");
  await page.fill("#zone-members", "CA, US, MX");
  await page.click("Save delivery zone");
  await page.see("CA, MX, US");

  await page.click("Create delivery method");
  await page.see("Name the method, choose shipping or pickup, and set its rate.");
  await page.click("Create delivery method", "form");
  await page.see("Could not save this delivery method. Fix the highlighted fields and save again.");
  await page.fill("#method-name", "Express");
  await page.choose("#method-zone", "North America");
  await page.click("Per item");
  await page.fill("#method-amount", "2.50");
  await page.fill("#method-min", "2");
  await page.fill("#method-max", "1");
  await page.click("Create delivery method", "form");
  await page.see("Enter at least the minimum number of days.");
  assert.equal(await accents(), 1);
  await checkLayouts("method-form", { mobile: true });
  await page.fill("#method-max", "4");
  await page.click("Create delivery method", "form");
  await page.see("Delivery method saved.");
  await page.see("USD 2.50 per item");
  const express = (await methods()).find((m) => m.name === "Express");
  assert.equal(express.calculator.kind, "per_item");
  assert.equal(express.delivery_zone_id, zone.id);
  await checkLayouts("delivery", { desktop: true, mobile: true });

  const methodUrl = `${url}/methods/${express.id}`;
  await page.click("Express");
  await until("method editor", async () => (await page.value("#method-amount")) === "2.50");
  assert.equal(await page.eval(() => document.querySelector("#method-zone").selectedOptions[0].text), "North America");
  await page.fill("#method-name", "Express Plus");
  await page.click("Flat rate");
  await page.fill("#method-amount", "9");
  await page.fill("#method-min", "");
  await page.click("Visible to shoppers");
  await page.click("Save delivery method");
  await page.see("Delivery method saved.");
  const edited = await api("GET", `/admin/delivery_methods/${express.id}`, staff);
  assert.equal(edited.name, "Express Plus");
  assert.equal(edited.calculator.kind, "flat_rate");
  assert.equal(edited.estimated_transit_business_days_min, null);
  assert.equal(edited.storefront_visible, false);
  await checkLayouts("method-editor");

  const digital = (await methods()).find((m) => m.fulfillment_type === "digital");
  await page.goto(`${url}/methods/${digital.id}`);
  await page.see("Digital items are delivered by download link after payment.");
  assert.equal(await page.disabled("Save delivery method"), undefined);

  step("delivery permissions and errors");
  page.requests.length = 0;
  await as(["read_settings"]);
  await page.goto(url);
  await page.see("North America");
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.endsWith("/delivery_methods")), false);
  assert.ok(!(await page.text()).includes("Create delivery"));
  await page.click("North America");
  await until("read-only zone", () => page.exists('section[aria-label="Delivery zone"] dl'));
  assert.equal(await page.exists("#zone-name"), false);
  await as(["read_delivery_methods", "write_delivery_methods"]);
  await page.goto(url);
  await page.see("Express Plus");
  assert.ok(!(await page.text()).includes("Create delivery zone"));
  await as(["read_delivery_methods"]);
  await page.goto(methodUrl);
  await page.see("Express Plus");
  assert.equal(await page.disabled("Save delivery method"), undefined);
  await as(["read_stock"]);
  await page.goto(`${base}/settings`);
  await page.see("Stock locations");
  await as(["write_customers"]);
  await page.goto(`${base}/settings`);
  await page.see("Imports and exports");
  assert.ok(!(await page.text()).includes("No settings available"));
  await checkLayouts("settings-imports");
  await page.rewriting((req, body) => (req.url.endsWith("/delivery_methods") ? { ...body, data: [] } : null));
  await page.goto(url);
  await page.see("No delivery methods yet");
  assert.equal(await accents(), 1);
  await checkLayouts("methods-empty");
  await page.rewriting(null);
  await loadFails("/delivery_zones", url, "Could not load delivery zones. Retry to view them.");
  await loadFails("/delivery_methods", url, "Could not load delivery methods. Retry to view them.");
  await loadFails(`/delivery_zones/${zone.id}`, `${url}?zone=${zone.id}`, "Could not load this delivery zone. Retry, or return to delivery.");
  await loadFails(`/delivery_methods/${express.id}`, methodUrl, "Could not load this delivery method. Retry, or return to delivery.");

  step("delete delivery setup");
  await page.click("Delete delivery method");
  await page.see("Shoppers will no longer be offered this delivery method.");
  await page.click("Delete delivery method", "dialog[open]");
  await page.see("Delivery method deleted.");
  await until("deleted flag dropped", async () => !(await page.path()).includes("?"));
  await page.gone("Express Plus");
  await api("POST", "/admin/delivery_methods", staff, { name: "Doomed", delivery_zone_id: zone.id, calculator: { kind: "flat_rate", amount: "1" } });
  await page.reload();
  await page.see("Doomed");
  await page.click("North America");
  await page.click("Delete delivery zone");
  await page.see("This deletes the zone and every delivery method in it.");
  await page.click("Delete delivery zone", "dialog[open]");
  await page.see("Delivery zone deleted.");
  await page.see("No delivery zones yet");
  await page.gone("Doomed");
  await page.click("Back to settings");
  await until("settings", async () => (await page.path()).endsWith("/settings"));
}

async function fulfillment({ store, base, shopper, variant, method }) {
  const staff = await staffHeaders(store);
  const place = async () => {
    const cart = await api("POST", "/store/carts", shopper, {});
    const guest = { ...shopper, "x-ecom-cart-token": cart.token };
    const path = `/store/carts/${cart.id}`;
    await api("POST", `${path}/items`, guest, { variant_id: variant, quantity: 3 });
    await api("PATCH", path, guest, {
      email: "ship@example.com",
      delivery_method_id: method,
      shipping_address: { first_name: "Lin", last_name: "Buyer", address1: "2 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
    });
    const pay = await api("GET", `${path}/payment_methods`, guest);
    await api("POST", `${path}/payments`, guest, { payment_method_id: pay.data[0].id });
    const ready = await api("GET", path, guest);
    return (await api("POST", `${path}/complete`, guest, { expected_total: ready.total })).order;
  };
  const order = await place();
  const url = `${base}/orders/${order.id}`;
  const list = async (o = order) => (await api("GET", `/admin/orders/${o.id}/fulfillments`, staff)).data;
  const card = 'section[aria-label="Fulfillment"]';
  const form = 'form[aria-label="Fulfill items"]';
  const badge = (want) => until(`order ${want}`, () => page.eval((want) => [...document.querySelectorAll(".page-header .eu-badge")].some((b) => b.innerText === want), want));
  const block = (n) => `li[aria-label="${order.number}-F${n}"]`;

  step("fulfillment");
  await page.goto(url);
  await page.see(`${order.number}-F1`);
  const [first] = await list();
  await page.see(first.stock_location_name);
  assert.equal(await accents(), 1);
  assert.equal(await page.disabled("Cancel order"), false);
  await checkLayouts("fulfillment");

  await page.click("Fulfill items", ".page-header");
  await page.see("Choose how many units of each item are going out. Enter a tracking number to record the shipment.");
  const qty = `#fulfill-${first.items[0].line_item_id}`;
  assert.equal(await page.value(qty), "3");
  assert.equal(await accents(), 1);
  assert.equal(await page.eval(() => document.querySelector('form[aria-label="Fulfill items"] input[type=checkbox]').checked), true);
  await page.fill(qty, "4");
  await page.fill("#carrier", "UPS");
  await page.click("Fulfill items", form);
  await page.see("Enter a whole number from 0 to 3.");
  await page.see("Enter a tracking number.");
  await checkLayouts("fulfill-error");
  await page.fill(qty, "1");
  await page.fill("#tracking-number", "1z999");
  await page.click("Fulfill items", ".page-header");
  await page.settled();
  assert.equal(await page.value(qty), "1");
  assert.equal(await page.value("#tracking-number"), "1z999");
  await page.intercepting((req) => (req.url.endsWith("/fulfill") ? { status: 422, body: { error: { code: "order_not_paid", message: "unpaid" } } } : null));
  await page.click("Fulfill items", form);
  await page.see("This order is not paid yet. Record the payment before fulfilling.");
  await page.intercepting(null);
  await checkLayouts("fulfill-form", { mobile: true });
  await page.click("Fulfill items", form);
  await page.see("Fulfillment saved.");
  await badge("partial");
  await page.see(`${order.number}-F2`);
  await page.see("1Z999");
  assert.equal(await page.disabled("Cancel order"), undefined);
  assert.deepEqual((await list()).map((f) => [f.status, f.items[0].quantity, f.carrier]), [["fulfilled", 1, "UPS"], ["unfulfilled", 2, null]]);
  await checkLayouts("fulfillment-partial", { desktop: true, mobile: true });

  await page.click("Edit tracking", block(1));
  assert.equal(await page.value("#tracking-number"), "1Z999");
  assert.equal(await accents(), 1);
  await page.fill("#tracking-number", "");
  await page.see("Enter the carrier's tracking number for this shipment.");
  await page.click("Save tracking");
  await page.see("Could not save tracking. Check the tracking number and save again.");
  await checkLayouts("tracking-form");
  await page.fill("#tracking-number", "trk2");
  await page.fill("#carrier", "");
  await page.click("Save tracking");
  await page.see("Tracking saved.");
  await page.see("TRK2");
  assert.equal((await list())[0].carrier, null);

  await page.click("Mark delivered", block(1));
  await page.see("Fulfillment marked delivered.");
  await until("delivered", () => page.eval((b) => document.querySelector(b)?.innerText.includes("delivered"), block(1)));

  await page.click("Cancel fulfillment", block(2));
  await page.see("This cancels the unfulfilled shipment and releases its allocated stock.");
  await page.click("Keep fulfillment", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await page.click("Cancel fulfillment", block(2));
  await page.click("Cancel fulfillment", "dialog[open]");
  await page.see("Fulfillment canceled.");
  await badge("delivered");
  assert.equal(await accents(), 0);

  step("fulfillment races and states");
  const other = await place();
  const otherUrl = `${base}/orders/${other.id}`;
  await page.goto(otherUrl);
  await page.see(`${other.number}-F1`);
  const [theirs] = await list(other);
  await api("POST", `/admin/orders/${other.id}/fulfillments/${theirs.id}/fulfill`, staff, { items: [{ line_item_id: theirs.items[0].line_item_id, quantity: 1 }] });
  await page.click("Cancel order");
  await page.click("Cancel order", "dialog[open]");
  await page.see("This order has shipped items, so it can no longer be canceled.");
  await badge("partial");
  await checkLayouts("cancel-refused");

  const rest = (await list(other))[1];
  await page.click("Edit tracking", `li[aria-label="${other.number}-F1"]`);
  await page.fill("#tracking-number", "later");
  await page.click("Save tracking");
  await page.see("Tracking saved.");
  await page.gone("This order has shipped items, so it can no longer be canceled.");
  await page.click("Fulfill items", ".page-header");
  await until("form", () => page.exists(form));
  await api("POST", `/admin/orders/${other.id}/fulfillments/${rest.id}/fulfill`, staff, { tracking_number: "OTHER" });
  // A repeat without tracking counts as the same shipment, so this one names another.
  await page.fill("#tracking-number", "MINE");
  await page.click("Fulfill items", form);
  await page.see("This fulfillment changed since you opened it. Its current status is shown.");
  await badge("fulfilled");

  // A fulfillment that changed before its form opened reloads the order with every control held.
  let stale = true;
  let opened = false;
  let openOrder;
  const orderGate = new Promise((done) => (openOrder = done));
  let orderHeld = false;
  await page.rewriting(async (req, body) => {
    if (stale && !opened && req.url.endsWith("/fulfillments")) {
      return { ...body, data: body.data.map((f, i) => (i === 1 ? { ...f, status: "unfulfilled", tracking_number: null, fulfilled_at: null } : f)) };
    }
    if (opened && req.method === "GET" && req.url.endsWith(`/orders/${other.id}`)) {
      orderHeld = true;
      await orderGate;
    }
    return null;
  });
  await page.reload();
  await until("stale fulfillment", () => page.disabled("Fulfill items").then((d) => d === false));
  opened = true;
  await page.click("Fulfill items", ".page-header");
  await until("held order", () => orderHeld);
  assert.equal(await page.disabled("Edit tracking"), true);
  openOrder();
  await page.see("This fulfillment changed since you opened it. Its current status is shown.");
  await page.rewriting(null);
  await page.click("Edit tracking", `li[aria-label="${other.number}-F1"]`);
  await page.fill("#tracking-number", "kept");
  await page.settled();
  assert.equal(await page.value("#tracking-number"), "kept");
  await page.click("Close form", card);

  await page.rewriting((req, body) => {
    if (!req.url.endsWith("/fulfillments")) return null;
    const f = { ...body.data[0], status: "unfulfilled", tracking_number: null, fulfilled_at: null };
    return { ...body, data: [f, { ...f, id: "second", number: "SECOND" }] };
  });
  await page.reload();
  await page.see("SECOND");
  assert.equal(await accents(), 1);
  await page.click("Fulfill items", 'li[aria-label="SECOND"]');
  await until("second form", () => page.exists(`li[aria-label="SECOND"] ${form}`));
  assert.equal(await accents(), 1);
  await checkLayouts("fulfillment-several");
  await page.rewriting((req, body) => (req.url.endsWith("/fulfillments") ? { ...body, data: [] } : null));
  await page.reload();
  await page.see("No fulfillments yet");
  await checkLayouts("fulfillment-empty");
  await as(["read_orders", "read_fulfillments"]);
  await page.reload();
  await page.see("OTHER");
  assert.equal(await page.disabled("Mark delivered"), undefined);
  await page.rewriting(null);
  await loadFails("/fulfillments", otherUrl, "Could not load fulfillments. Retry to manage shipping for this order.");
  await page.see("OTHER");
  assert.ok(await page.exists(card));
  return [order, other];
}

async function payments({ store, base, orders: [order, other] }) {
  const staff = await staffHeaders(store);
  const url = `${base}/orders/${order.id}`;
  const card = 'section[aria-label="Payment"]';
  const capture = 'form[aria-label="Capture payment"]';
  const refund = 'form[aria-label="Issue refund"]';
  const payment = async (o = order) => (await api("GET", `/admin/orders/${o.id}/payments`, staff)).data[0];
  const refunds = async () => (await api("GET", `/admin/orders/${order.id}/refunds`, staff)).data;
  const badge = (want) => until(`order ${want}`, () => page.eval((want) => [...document.querySelectorAll(".page-header .eu-badge")].some((b) => b.innerText === want), want));
  const closed = () => until("dialog closed", async () => !(await page.exists("dialog[open]")));
  const refuse = (method, suffix, status, code) => page.intercepting((req) => (req.method === method && req.url.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));
  const { amount } = await payment();
  const full = `USD ${amount}`;

  step("capture payment");
  await page.goto(url);
  await page.see("No refunds issued");
  await page.see("Capture payment");
  assert.equal(await accents(), 0);
  await checkLayouts("payment-actions");

  await page.click("Capture payment", card);
  await page.see("Enter the amount to collect from this payment.");
  assert.equal(await page.value("#payment-amount"), amount);
  await until("amount focused", () => page.eval(() => document.activeElement?.id === "payment-amount"));
  await page.fill("#payment-amount", "1");
  await page.click("Capture payment", capture);
  await page.see("Only the full payment amount can be captured.");
  assert.equal(await page.exists("dialog[open]"), false);
  await checkLayouts("capture-error");
  await page.fill("#payment-amount", amount);
  await page.click("Capture payment", capture);
  await page.see(`${full} will be collected through Pay later.`);
  assert.equal(await page.eval(() => document.querySelector('dialog[open] .eu-button:last-child').dataset.variant), "default");
  await checkLayouts("capture-confirm");
  await page.click("Leave uncaptured", "dialog[open]");
  await closed();
  assert.equal((await payment()).status, "pending");

  await refuse("POST", "/capture", 503, "provider_unavailable");
  await page.click("Capture payment", capture);
  await page.click("Capture payment", "dialog[open]");
  await page.see("The payment provider is unavailable. Try again in a moment.");
  await page.intercepting(null);
  await checkLayouts("capture-refused");
  const tracking = 'form[aria-label="Edit tracking"]';
  await page.rewriting((req, body) => (req.url.endsWith("/fulfillments")
    ? { ...body, data: body.data.map((f) => ({ ...f, status: "fulfilled", delivered_at: null })) }
    : null));
  await page.reload();
  await page.click("Edit tracking", 'section[aria-label="Fulfillment"]');
  await page.fill("#tracking-number", "typed");
  await page.click("Capture payment", card);
  await until("capture form", () => page.exists(capture));
  await page.click("Capture payment", capture);
  await page.click("Capture payment", "dialog[open]");
  await page.see("Payment captured.");
  assert.equal(await page.exists(tracking), false);
  await page.rewriting(null);
  await badge("paid");
  await page.see("Issue refund");
  assert.equal(await page.disabled("Capture payment"), undefined);
  assert.equal((await payment()).status, "completed");

  step("refund payment");
  await refuse("GET", "/payments", 500, "internal_error");
  await page.click("Issue refund", card);
  await page.see("Could not load refundable payments. Retry to issue a refund.");
  await checkLayouts("refund-load-error");
  await page.intercepting(null);
  await page.click("Retry load", card);
  await page.see(`Enter the amount to return to the customer. Up to ${full} can be refunded.`);
  await until("refund focused", () => page.eval(() => document.activeElement?.id === "payment-amount"));
  await page.click("Issue refund", refund);
  await page.see("Enter an amount above zero in this currency.");
  await page.fill("#payment-amount", "100000");
  await page.click("Issue refund", refund);
  await page.see("The refund is more than the remaining balance. Enter a smaller amount.");
  await checkLayouts("refund-error");
  await page.viewport(375, 812);
  await page.fill("#payment-amount", "30");
  await page.click("Issue refund", refund);
  await page.see("USD 30.00 will be refunded to Pay later. This cannot be undone.");
  await page.key("Escape");
  await closed();
  assert.equal((await refunds()).length, 0);
  await page.losing((req) => req.method === "POST" && req.url.endsWith("/refunds"));
  await page.click("Issue refund", refund);
  await page.click("Issue refund", "dialog[open]");
  await page.see("Could not issue this refund. Check the amount and reload the payment before trying again.");
  await page.losing(null);
  assert.equal((await refunds()).length, 1);
  await page.click("Issue refund", card);
  await until("refund reopened", () => page.exists(refund));
  await page.click("Close form", refund);
  await page.click("Issue refund", card);
  await until("refund reopened again", () => page.exists(refund));
  await page.fill("#payment-amount", "30.00");
  await page.click("Issue refund", refund);
  const releaseRefunds = await hold("/refunds");
  await page.click("Issue refund", "dialog[open]");
  await releaseRefunds.held();
  assert.equal(await page.exists('section[aria-label="Refunds"] [role="status"][aria-busy="true"]'), false, "refunds stay while reloading");
  await releaseRefunds();
  await page.see("Refund issued.");
  assert.equal((await refunds()).length, 1);
  assert.equal(await page.disabled("Retry refund"), undefined);
  await badge("partially_refunded");
  await until("refund listed", () => page.eval(() => document.querySelector('section[aria-label="Refunds"] tbody')?.innerText.includes("USD 30.00")));
  assert.equal(await page.disabled("Void payment"), undefined);
  await checkLayouts("refunds");

  await page.intercepting((req) => (req.method === "POST" && req.url.endsWith("/refunds")
    ? { status: 502, body: {} }
    : null));
  await page.click("Issue refund", card);
  await page.fill("#payment-amount", "20");
  await page.click("Issue refund", refund);
  await page.click("Issue refund", "dialog[open]");
  await page.see("Issue refund (USD 20.00) could not be confirmed.");
  await page.intercepting(null);
  await api("POST", `/admin/orders/${order.id}/refunds`, staff, { payment_id: (await payment()).id, amount: "10.00" });
  await page.click("Retry refund", card);
  await page.click("Issue refund", "dialog[open]");
  await until("refusal on the card", () => page.eval((card) => document.querySelector(`${card} [role=alert]`)?.innerText === "The refund is more than the remaining balance. Enter a smaller amount.", card));
  assert.equal(await page.disabled("Retry refund"), undefined);
  await checkLayouts("retry-refused");

  const left = (await payment()).refundable_amount;
  await page.click("Issue refund", card);
  await page.see(`Up to USD ${left} can be refunded.`);
  await api("POST", `/admin/orders/${order.id}/refunds`, staff, { payment_id: (await payment()).id, amount: "1.00" });
  const rest = (await payment()).refundable_amount;
  await page.fill("#payment-amount", left);
  await page.click("Issue refund", refund);
  await page.click("Issue refund", "dialog[open]");
  await page.see("The refund is more than the remaining balance. Enter a smaller amount.");
  await page.see(`Up to USD ${rest} can be refunded.`);
  assert.equal(await page.value("#payment-amount"), left);
  await checkLayouts("refund-stale");
  await page.fill("#payment-amount", rest);
  await page.losing((req) => req.method === "POST" && req.url.endsWith("/refunds"));
  await page.click("Issue refund", refund);
  await page.click("Issue refund", "dialog[open]");
  await page.see(`Issue refund (USD ${rest}) could not be confirmed.`);
  await page.losing(null);
  await badge("refunded");
  assert.equal(await page.disabled("Issue refund"), undefined);
  await checkLayouts("refund-held");
  await page.click("Retry refund", card);
  await page.see(`USD ${rest} will be refunded to Pay later. This cannot be undone.`);
  await page.click("Issue refund", "dialog[open]");
  await page.see("Refund issued.");
  assert.equal(await page.disabled("Retry refund"), undefined);
  assert.equal((await refunds()).length, 4);
  await until("four refunds", () => page.eval(() => document.querySelectorAll('section[aria-label="Refunds"] tbody tr').length === 4));
  assert.equal(await page.disabled("Issue refund"), undefined);

  step("void payment");
  const otherUrl = `${base}/orders/${other.id}`;
  await page.goto(otherUrl);
  await page.click("Capture payment", card);
  await page.fill("#payment-amount", "5");
  const release = await hold("/fulfillments");
  await page.click("Mark delivered", 'section[aria-label="Fulfillment"]');
  await release.held();
  assert.ok(await page.exists('section[aria-label="Fulfillment"] li'), "fulfillments stay while reloading");
  assert.equal(await page.exists('section[aria-label="Fulfillment"] [role="status"][aria-busy="true"]'), false);
  await release();
  await page.see("Fulfillment marked delivered.");
  assert.ok(await page.eval(() =>
    [...document.querySelectorAll('section[aria-label="Fulfillment"] li .eu-badge')].some((b) => b.innerText === "delivered")));
  assert.equal(await page.value("#payment-amount"), "5");
  await page.click("Close form", capture);
  await page.viewport(375, 812);
  await page.click("Void payment", card);
  await page.see("This releases the payment and the customer will not be charged for it.");
  await checkLayouts("void-confirm");
  await page.click("Keep payment", "dialog[open]");
  await closed();
  await refuse("POST", "/void", 500, "internal_error");
  await page.click("Void payment", card);
  await page.click("Void payment", "dialog[open]");
  await page.see("Could not void this payment. Reload the payment to check its status before trying again.");
  await page.intercepting(null);
  await checkLayouts("void-error");
  await page.viewport(375, 812);
  await page.click("Void payment", card);
  // A failed order read after a write is retried while the page stays held.
  let reads = 0;
  let openRead;
  const readGate = new Promise((done) => (openRead = done));
  await page.rewriting(async (req) => {
    if (req.method === "GET" && req.url.endsWith(`/orders/${other.id}`)) {
      reads += 1;
      if (reads === 1) return { unexpected: true };
      await readGate;
    }
    return null;
  });
  await page.click("Void payment", "dialog[open]");
  await until("order read retried", () => reads === 2);
  assert.equal(await page.eval((card) => [...document.querySelectorAll(`${card} button`)].filter((b) => b.getClientRects().length).every((b) => b.disabled), card), true);
  openRead();
  await page.see("Payment voided.");
  await page.rewriting(null);
  assert.equal((await payment(other)).status, "void");
  assert.equal(await page.disabled("Void payment"), undefined);
  assert.equal(await page.disabled("Capture payment"), undefined);
  await checkLayouts("payment-voided");

  step("payment permissions and states");
  await page.rewriting((req, body) => (req.url.endsWith("/payments")
    ? { ...body, data: body.data.map((p) => ({ ...p, status: "processing", can_capture: true, can_void: true })) }
    : null));
  await page.reload();
  await page.see("Payment is still being confirmed.");
  await page.see("Capture payment");
  await checkLayouts("payment-reclaimable");
  await page.rewriting((req, body) => (req.url.endsWith("/payments")
    ? { ...body, data: body.data.map((p) => ({ ...p, status: "processing", outcome_unknown: true, can_capture: true, can_void: true })) }
    : null));
  await page.reload();
  await page.see("Payment outcome is unknown.");
  assert.equal(await page.disabled("Capture payment"), undefined);
  assert.equal(await page.disabled("Void payment"), undefined);
  await page.rewriting((req, body) => (req.url.endsWith("/payments") ? { ...body, data: [] } : null));
  await page.reload();
  await page.see("No payments recorded.");
  await checkLayouts("payment-empty");
  await page.rewriting((req, body) => {
    if (req.url.endsWith("/me")) return { ...body, permissions: ["read_orders", "read_payments", "read_refunds"] };
    if (req.url.endsWith("/payments")) return { ...body, data: body.data.map((p) => ({ ...p, can_capture: true, can_void: true, refundable_amount: p.amount })) };
    return null;
  });
  await page.goto(url);
  await until("read-only refunds", () => page.exists('section[aria-label="Refunds"] tbody'));
  await page.see("Pay later");
  assert.equal(await page.exists(`${card} button`), false);
  await page.rewriting(null);
  await loadFails("/refunds", url, "Could not load refunds. Retry to view them.");
  await until("refunds again", () => page.exists('section[aria-label="Refunds"] tbody'));
  await page.click("Back to orders");
  await until("list shows refunded", () => page.eval((n) => [...document.querySelectorAll("tbody tr")].some((r) => r.innerText.includes(n) && r.innerText.includes("refunded")), order.number));
}

async function paymentMethods({ store, base, shopper, variant, method }) {
  const staff = await staffHeaders(store);
  const url = `${base}/settings/payments`;
  const methods = async () => (await api("GET", "/admin/payment_methods", staff)).data;
  const saveError = "Could not save this payment method. Fix the highlighted fields and save again.";
  const inUse = "Payments are still open on this method. Turn it off instead.";
  const cart = async () => {
    const created = await api("POST", "/store/carts", shopper, {});
    const guest = { ...shopper, "x-ecom-cart-token": created.token };
    const path = `/store/carts/${created.id}`;
    await api("POST", `${path}/items`, guest, { variant_id: variant, quantity: 1 });
    await api("PATCH", path, guest, {
      email: "pay@example.com",
      delivery_method_id: method,
      shipping_address: { first_name: "Sam", last_name: "Buyer", address1: "3 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
    });
    return { guest, path };
  };
  const remove = async () => {
    await page.click("Delete payment method");
    await page.see("Shoppers will no longer be able to pay with this method.");
    await page.click("Delete payment method", "dialog[open]");
  };

  step("payment methods");
  if (kernel.stripe) kernel.cli("plugin", "install", "bundled:ecom.stripe");
  await page.goto(`${base}/settings`);
  await page.see("Selling");
  await checkLayouts("settings-payments");
  await page.click("Payments", "main");
  // Payment methods can take longer than the default wait while the machine is busy.
  await until("Pay later", async () => (await page.text()).includes("Pay later"), 60000);
  assert.equal(await accents(), 1);

  await page.click("Add payment method");
  await page.see("Choose a provider and the name shoppers see at checkout.");
  await page.click("Add payment method", "form");
  await page.see(saveError);
  await until("name error", () => page.exists('#payment-name[aria-invalid="true"]'));
  await page.choose("#payment-provider", "Offline");
  assert.equal(await page.exists("#payment-secret_key"), false);
  await page.fill("#payment-name", "Cash on pickup");
  await page.fill("#payment-description", "Pay when you collect your order.");
  assert.equal(await accents(), 1);
  await page.click("Add payment method", "form");
  await page.see("Payment method saved.");
  await until("form closed", async () => (await page.path()) === `/admin/${store}/settings/payments`);
  const cash = (await methods()).find((m) => m.name === "Cash on pickup");
  assert.equal(cash.provider, "ecom.payments:offline");

  await page.click("Cash on pickup");
  await page.gone("Payment method saved.");
  await until("cash editor", async () => (await page.value("#payment-name")) === "Cash on pickup");
  assert.equal(await page.exists("#payment-provider"), false);
  await page.fill("#payment-name", "Cash");
  await page.fill("#payment-description", "");
  await page.click("Active");
  await page.click("Save payment method");
  await page.see("Payment method saved.");
  const edited = await api("GET", `/admin/payment_methods/${cash.id}`, staff);
  assert.equal(edited.name, "Cash");
  assert.equal(edited.description, null);
  assert.equal(edited.active, false);
  await until("cash disabled", () => page.eval(() => [...document.querySelectorAll("tbody tr")].some((r) => r.innerText.includes("Cash") && r.innerText.includes("disabled"))));

  await api("PATCH", `/admin/payment_methods/${cash.id}`, staff, { active: true });
  const offline = await cart();
  await api("POST", `${offline.path}/payments`, offline.guest, { payment_method_id: cash.id });
  const ready = await api("GET", offline.path, offline.guest);
  const placed = (await api("POST", `${offline.path}/complete`, offline.guest, { expected_total: ready.total })).order;
  await page.goto(`${url}?edit=${cash.id}`);
  await remove();
  await page.see(inUse);
  await checkLayouts("payment-method-in-use", { mobile: true });
  const [held] = (await api("GET", `/admin/orders/${placed.id}/payments`, staff)).data;
  await api("POST", `/admin/orders/${placed.id}/payments/${held.id}/void`, staff, {});
  await page.click("Delete payment method");
  await page.click("Keep payment method", "dialog[open]");
  await remove();
  await page.see("Payment method deleted.");
  await page.gone("Cash");

  let target = (await methods())[0];
  if (kernel.stripe) {
    step("stripe payment method");
    await page.click("Add payment method");
    await page.choose("#payment-provider", "Stripe");
    await until("secret fields", () => page.exists('input#payment-secret_key[type="password"]'));
    assert.ok(await page.exists('input#payment-webhook_secret[type="password"]'));
    await page.fill("#payment-name", "Card");
    await page.click("Add payment method", "form");
    await until("secret required", () => page.exists('#payment-secret_key[aria-invalid="true"]'));
    await checkLayouts("stripe-new");
    await page.fill("#payment-secret_key", "sk_test_local_mock");
    await page.click("Add payment method", "form");
    await until("webhook URL", () => page.exists("#payment-webhook-url"));
    await page.see("Payment method saved.");
    const card = (await methods()).find((m) => m.name === "Card");
    target = card;
    assert.equal(await page.path(), `/admin/${store}/settings/payments?edit=${card.id}`);
    assert.equal(await page.eval(() => document.querySelector("#payment-webhook-url").innerText), card.webhook_url);
    assert.equal(await page.value("#payment-secret_key"), "");
    assert.equal(await page.value("#payment-webhook_secret"), "");
    await page.see("A secret is stored. Leave this blank to keep it.");
    await page.see("No secret is stored yet.");
    await page.eval(() => {
      const write = navigator.clipboard.writeText.bind(navigator.clipboard);
      navigator.clipboard.writeText = (text) => ((window.copied = text), write(text).catch(() => {}));
    });
    await page.click("Copy URL");
    await page.see("Copied");
    assert.equal(await page.eval(() => window.copied), card.webhook_url);
    assert.equal(await accents(), 1);
    await checkLayouts("stripe-editor", { desktop: true, mobile: true });

    await page.fill("#payment-webhook_secret", "whsec_local_mock");
    await page.click("Save payment method");
    await until("editor closed", async () => !(await page.path()).includes("?"));
    const saved = await api("GET", `/admin/payment_methods/${card.id}`, staff);
    assert.equal(saved.secrets.secret_key, card.secrets.secret_key);
    assert.ok(saved.secrets.webhook_secret);
    await checkLayouts("payment-methods", { desktop: true });

    // The stored key still opens a checkout on the mock, and that open session blocks deletion.
    const settings = await api("GET", "/admin/store", staff);
    await api("PATCH", "/admin/store", staff, { storefront_url: "https://shop.example", lock_version: settings.lock_version });
    const hosted = await cart();
    const session = await api("POST", `${hosted.path}/payment_sessions`, hosted.guest, { payment_method_id: card.id, return_url: "https://shop.example/return" });
    const redirect = session.client_data.redirect_url;
    assert.ok(redirect.startsWith(kernel.stripe), redirect);
    await page.click("Card");
    await page.viewport(375, 812);
    await remove();
    await page.see(inUse);
    // The refusal shows where staff are looking, without scrolling.
    assert.ok(await page.eval((text) => {
      const banner = [...document.querySelectorAll('[role="alert"]')].find((b) => b.innerText.includes(text));
      const box = banner.getBoundingClientRect();
      return window.scrollY > 0 && box.top >= 0 && box.bottom <= window.innerHeight;
    }, inUse), "delete refusal is on screen");
    await page.viewport(1280, 900);
    const paid = await fetch(`${redirect}/pay`, { method: "POST", redirect: "manual" });
    assert.equal(paid.status, 303);
    const done = await api("POST", `${hosted.path}/payment_sessions/${session.id}/complete`, hosted.guest, {});
    assert.equal(done.status, "completed");
    await page.click("Close form");
  } else {
    console.log("skipped: Stripe payment method steps need stripe-mock beside ECOM_BIN or at STRIPE_MOCK_BIN");
  }

  step("payment method permissions and errors");
  await as(["read_settings"]);
  await page.goto(`${url}?new`);
  await page.see(target.name);
  assert.ok(!(await page.text()).includes("Add payment method"));
  await page.click(target.name);
  await until("read-only method", () => page.exists('section[aria-label="Payment method"] dl'));
  assert.equal(await page.exists("#payment-name"), false);
  assert.equal(await page.disabled("Delete payment method"), undefined);
  if (target.webhook_url) await page.see("Copy URL");
  await checkLayouts("payment-method-read-only");
  await as(["read_delivery_methods"]);
  await page.goto(`${base}/settings`);
  await page.see("Shipping");
  assert.ok(!(await page.text()).includes("Selling"));
  page.requests.length = 0;
  await page.goto(url);
  await page.settled();
  await until("signed in", () => page.requests.some((r) => r.url.endsWith("/me")));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/payment_methods")), false);

  await page.rewriting((req, body) => (req.url.endsWith("/payment_methods") ? { ...body, data: [] } : null));
  await page.goto(url);
  await page.see("No payment methods yet");
  await page.see("Add a payment method so shoppers can check out.");
  assert.equal(await accents(), 1);
  await checkLayouts("payment-methods-empty");
  await page.rewriting((req, body) => (req.url.endsWith("/payment_providers") ? { ...body, data: [] } : null));
  await page.goto(`${url}?new`);
  await page.see("Choose a provider and the name shoppers see at checkout.");
  assert.equal(await page.exists("#payment-name"), false);
  await checkLayouts("payment-providers-empty");
  await page.rewriting(null);

  await loadFails("/payment_methods", url, "Could not load payment methods. Retry, or sign in again if your session expired.");
  await loadFails(`/payment_methods/${target.id}`, `${url}?edit=${target.id}`, "Could not load this payment method. Retry, or return to payment methods.");
  await loadFails("/payment_providers", `${url}?new`, "Could not load payment providers. Retry, or return to payment methods.");
  await until("providers again", () => page.exists("#payment-provider"));
  await page.goto(`${url}?edit=00000000-0000-7000-8000-000000000000`);
  await page.see("This page does not exist.");

  if (kernel.stripe) {
    await page.goto(`${url}?edit=${target.id}`);
    await remove();
    await page.see("Payment method deleted.");
    await page.gone("Card");
  }
  await page.click("Back to settings");
  await until("settings", async () => (await page.path()).endsWith("/settings"));
}

async function pricing({ store, base, shopper, variant, method, productPath }) {
  const staff = await staffHeaders(store);
  const promotions = async () => (await api("GET", "/admin/promotions", staff)).data;
  const categories = async () => (await api("GET", "/admin/tax_categories", staff)).data;
  const rates = async () => (await api("GET", "/admin/tax_rates", staff)).data;
  const market = async () => (await api("GET", "/admin/markets", staff)).data.find((m) => m.is_default);
  const when = (selector, value) => page.eval((selector, value) => {
    const el = document.querySelector(selector);
    el.value = value;
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }, selector, value);
  const invalid = (selector) => until(`${selector} error`, () => page.exists(`${selector}[aria-invalid="true"]`));
  const checked = (selector) => page.eval((selector) => document.querySelector(selector)?.checked, selector);
  const selected = (selector) => page.eval((selector) => document.querySelector(selector)?.selectedOptions[0]?.text, selector);
  const remove = async (label, message) => {
    await page.click(label);
    await page.see(message);
    await page.click(label, "dialog[open]");
  };
  const refuse = (verb, suffix, status, code) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));
  const used = "This promotion has been used on an order. Give it an end date to stop it.";
  const promoError = "Could not save this promotion. Fix the highlighted fields and save again.";

  step("promotions");
  // A store time zone other than UTC, so the conversion shows.
  const settings = await api("GET", "/admin/store", staff);
  await api("PATCH", "/admin/store", staff, { timezone: "Asia/Kolkata", lock_version: settings.lock_version });
  await page.click("Promotions", "nav");
  await page.see("No promotions yet");
  await page.see("Create a promotion to discount orders automatically or with a coupon code.");
  assert.equal(await accents(), 1);
  await checkLayouts("promotions-empty");
  await page.click("Create promotion");
  await page.see("Name the promotion and choose whether it applies automatically or with a coupon code.");
  await page.see("Times are in Asia/Kolkata.");
  assert.equal(await accents(), 1);
  await page.click("Create promotion", 'form[aria-label="Create promotion"]');
  await page.see(promoError);
  await invalid("#promotion-code");
  await checkLayouts("promotion-errors");
  const create = () => page.click("Create promotion", 'form[aria-label="Create promotion"]');
  await page.fill("#promotion-name", "Welcome");
  await page.fill("#promotion-description", "First order");
  await page.fill("#promotion-code", "WELCOME10");
  await page.fill("#promotion-value", "120");
  await create();
  await page.see("Enter a percentage above 0 and at most 100, such as 10.");
  await page.fill("#promotion-value", "10");
  await page.fill("#promotion-minimum", "10");
  await page.fill("#promotion-limit", "50");
  await when("#promotion-starts", "2026-01-01T10:00");
  await when("#promotion-ends", "2099-01-01T10:00");
  await checkLayouts("promotion-form", { mobile: true });
  await create();
  await page.see("Promotion saved.");
  await until("promotion route", async () => /promotions\/[0-9a-f-]{36}$/.test(await page.path()));
  const [coupon] = await promotions();
  assert.equal(coupon.code, "welcome10");
  assert.equal(coupon.starts_at, "2026-01-01T04:30:00.000Z");
  assert.equal(coupon.usage_limit, 50);
  assert.equal(coupon.rules[0].config.amount_min, "10.00");
  assert.equal(coupon.actions[0].calculator.config.percent, "10");
  assert.equal(await page.value("#promotion-starts"), "2026-01-01T10:00");
  await page.see("0 / 50");
  await page.fill("#promotion-value", "20");
  await page.eval(() => document.querySelector("#promotion-ends").focus());
  await page.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  assert.equal(await page.eval(() => document.querySelector("#promotion-ends").validity.badInput), true);
  await page.click("Save promotion");
  await invalid("#promotion-ends");
  assert.equal((await api("GET", `/admin/promotions/${coupon.id}`, staff)).expires_at, coupon.expires_at);
  await when("#promotion-ends", "2099-01-01T10:00");
  await when("#promotion-ends", "");
  await page.eval(() => { const n = document.querySelector("#promotion-limit"); n.focus(); n.select(); });
  await page.send("Input.dispatchKeyEvent", { type: "keyDown", key: "e", code: "KeyE", windowsVirtualKeyCode: 69, text: "e" });
  await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: "e", code: "KeyE", windowsVirtualKeyCode: 69 });
  await page.click("Save promotion");
  await invalid("#promotion-limit");
  await page.fill("#promotion-limit", "50");
  await page.click("Save promotion");
  await page.see("20%");
  const edited = await api("GET", `/admin/promotions/${coupon.id}`, staff);
  assert.equal(edited.expires_at, null);
  assert.equal(edited.starts_at, coupon.starts_at);
  await checkLayouts("promotion-editor", { desktop: true });

  await page.click("Back to promotions");
  await page.click("Create promotion", "header");
  await page.fill("#promotion-name", "Copycat");
  await page.fill("#promotion-code", "welcome10");
  await page.fill("#promotion-value", "5");
  await create();
  await page.see("That code is already in use. Enter another code.");
  await invalid("#promotion-code");
  await page.click("Automatic");
  await until("code hidden", async () => !(await page.exists("#promotion-code")));
  await page.fill("#promotion-name", "Autumn sale");
  await page.click("Fixed amount");
  await page.see("Amount off (USD)");
  await page.fill("#promotion-value", "2");
  await create();
  await page.see("Promotion saved.");
  const auto = (await promotions()).find((p) => p.name === "Autumn sale");
  assert.equal(auto.kind, "automatic");
  assert.equal(auto.code, null);
  assert.equal(auto.actions[0].calculator.config.amount.amount, "2.00");
  await page.click("Back to promotions");
  await page.see("Autumn sale");
  await page.see("2 items");
  await checkLayouts("promotions", { desktop: true, mobile: true });
  await page.fill("#search", "nothing");
  await page.click("Search promotions");
  await page.see("No matches for this search");
  await page.fill("#search", "welcome");
  await page.key("Enter");
  await page.see("1 item");
  await page.fill("#search", "");
  await page.key("Enter");
  await page.see("Autumn sale");

  const gone = await api("POST", "/admin/products", staff, { name: "Retired" });
  const spare = await api("POST", "/admin/promotions", staff, { name: "Spare", kind: "automatic",
    rules: [{ kind: "product", config: { match_policy: "any" }, product_ids: [gone.id] },
      { kind: "item_total", config: { amount_min: "20", operator_min: "gt" } }],
    actions: [{ kind: "order_discount", calculator: { kind: "flat_percent_item_total", config: { percent: "1" } } }] });
  await api("DELETE", `/admin/products/${gone.id}`, staff);
  await page.goto(`${base}/promotions/${spare.id}`);
  await page.see("This promotion has other conditions or discounts that are not shown here and are kept as they are.");
  await page.fill("#promotion-name", "Spare two");
  await page.click("Save promotion");
  await page.see("Promotion saved.");
  const kept = await api("GET", `/admin/promotions/${spare.id}`, staff);
  assert.deepEqual(kept.rules, spare.rules);
  assert.deepEqual(kept.actions, spare.actions);
  await refuse("DELETE", `/promotions/${spare.id}`, 500, "internal_error");
  await remove("Delete promotion", "This promotion will be removed from open carts and deleted.");
  await page.see("Could not delete this promotion.");
  await page.intercepting(null);
  await remove("Delete promotion", "This promotion will be removed from open carts and deleted.");
  await page.see("Promotion deleted.");
  await until("deleted flag dropped", async () => !(await page.path()).includes("?"));
  await page.gone("Spare");

  step("promotion permissions and errors");
  await as(["read_promotions"]);
  await page.goto(`${base}/promotions?new`);
  await page.see("Autumn sale");
  const readOnly = await page.text();
  assert.ok(!readOnly.includes("Create promotion") && !readOnly.includes("Open tax settings"));
  await page.click("Autumn sale");
  await until("read-only promotion", () => page.exists('section[aria-label="Promotion"] dl'));
  assert.equal(await page.disabled("Save promotion"), undefined);
  assert.equal(await page.exists("#promotion-name"), false);
  await checkLayouts("promotion-read-only");
  await as(["read_products"]);
  page.requests.length = 0;
  await page.goto(`${base}/promotions`);
  await until("signed in", () => page.requests.some((r) => r.url.endsWith("/me")));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/promotions")), false);
  await page.rewriting(null);
  await loadFails("/promotions", `${base}/promotions`, "Could not load promotions. Retry, or sign in again if your session expired.");
  await loadFails(`/promotions/${auto.id}`, `${base}/promotions/${auto.id}`, "Could not load this promotion. Retry, or return to promotions.");
  await page.goto(`${base}/promotions/00000000-0000-7000-8000-000000000000`);
  await page.see("This page does not exist.");

  step("tax settings");
  const taxes = `${base}/settings/taxes`;
  await page.goto(`${base}/promotions`);
  await page.click("Open tax settings");
  await page.see("No tax rates yet");
  await page.see("Choose whether your prices already include tax.");
  await until("exclusive", () => checked('input[value="exclusive"]'));
  assert.equal(await accents(), 1);
  await checkLayouts("taxes-empty");
  await page.click("Create tax category");
  await page.see("Name a group of products taxed the same way.");
  await page.click("Create tax category", 'form[aria-label="Create tax category"]');
  await page.see("Could not save this tax category. Fix the highlighted fields and save again.");
  await page.fill("#tax-category-name", "default");
  await page.click("Create tax category", 'form[aria-label="Create tax category"]');
  await page.see("That name is already in use. Choose another name.");
  await checkLayouts("tax-category-form");
  await page.fill("#tax-category-name", "Ceramics");
  await page.click("Create tax category", 'form[aria-label="Create tax category"]');
  await page.see("Tax category saved.");
  await page.see("Ceramics");
  const ceramics = (await categories()).find((c) => c.name === "Ceramics");
  const fallback = (await categories()).find((c) => c.is_default);
  await page.goto(`${taxes}?tax_category=${fallback.id}`);
  await page.see("The default tax category cannot be deleted. Make another category the default first.");
  assert.equal(await page.disabled("Delete tax category"), undefined);
  await page.click("Close form");
  await page.click("Ceramics");
  await until("category editor", async () => (await page.value("#tax-category-name")) === "Ceramics");
  await page.fill("#tax-category-name", "Pottery");
  await page.click("Save tax category");
  await page.see("Pottery");

  await page.click("Create tax rate");
  await page.see("Enter a percentage and the tax category it applies to.");
  assert.equal(await page.value("#tax-rate-country"), "US");
  await page.click("Create tax rate", 'form[aria-label="Create tax rate"]');
  await page.see("Could not save this tax rate. Fix the highlighted fields and save again.");
  await invalid("#tax-rate-percent");
  await page.fill("#tax-rate-country", "");
  await until("state off", () => page.eval(() => document.querySelector("#tax-rate-state").disabled));
  await page.fill("#tax-rate-country", "us");
  await until("state on", () => page.eval(() => !document.querySelector("#tax-rate-state").disabled));
  await page.fill("#tax-rate-name", "Sales");
  await page.fill("#tax-rate-percent", "8.25");
  await page.choose("#tax-rate-category", "Pottery");
  assert.equal(await accents(), 1);
  await checkLayouts("tax-rate-form", { mobile: true });
  await page.click("Create tax rate", 'form[aria-label="Create tax rate"]');
  await page.see("Tax rate saved.");
  await page.see("8.25%");
  const [rate] = await rates();
  assert.equal(rate.rate, "0.0825");
  assert.equal(rate.tax_category_id, ceramics.id);
  assert.equal(rate.country_code, "US");
  await page.click("Sales");
  await until("rate editor", async () => (await page.value("#tax-rate-percent")) === "8.25");
  assert.equal(await selected("#tax-rate-category"), "Pottery");
  await page.fill("#tax-rate-percent", "10");
  await page.click("Save tax rate");
  await page.see("10%");
  await checkLayouts("taxes", { desktop: true, mobile: true });

  await refuse("PATCH", `/markets/${(await market()).id}`, 500, "internal_error");
  await page.click("Prices include tax");
  await page.click("Save tax mode");
  await page.see("Could not save the tax mode. Retry, or reload the page to see the current value.");
  await checkLayouts("tax-mode-error");
  await page.intercepting(null);

  step("product tax category");
  await page.goto(`${kernel.origin}${productPath}`);
  await page.see("This product uses the default tax category and ships as a physical item.");
  await page.choose("#tax-category", "Pottery");
  await page.fill("#price-0", "100000000000000000000");
  await page.click("Save product");
  await page.see(saveError);
  await invalid("#price-0");
  await page.see("This price is too large or has too many decimals for the currency.");
  await checkLayouts("product-price-error");
  await page.fill("#price-0", "18.00");
  await page.click("Save product");
  await page.see("Product saved.");
  const productId = productPath.split("/").pop();
  assert.equal((await api("GET", `/admin/products/${productId}`, staff)).tax_category_id, ceramics.id);
  await page.reload();
  await until("saved tax category", async () => (await selected("#tax-category")) === "Pottery");
  await loadFails("/tax_categories", `${kernel.origin}${productPath}`, "Could not load tax and delivery options. Retry to change them.");
  await until("tax options again", () => page.exists("#tax-category"));
  await as(["read_products", "read_settings"]);
  await page.reload();
  await until("read-only tax category", () => page.eval(() => document.querySelector("#tax-category")?.disabled));
  await as(["read_products", "write_products"]);
  page.requests.length = 0;
  await page.reload();
  await until("editor", () => page.exists("#name"));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/tax_categories")), false);
  await page.rewriting(null);

  step("typed order totals");
  const place = async (code) => {
    const cart = await api("POST", "/store/carts", shopper, {});
    const guest = { ...shopper, "x-ecom-cart-token": cart.token };
    const path = `/store/carts/${cart.id}`;
    await api("POST", `${path}/items`, guest, { variant_id: variant, quantity: 1 });
    await api("PATCH", path, guest, {
      email: "tax@example.com",
      delivery_method_id: method,
      shipping_address: { first_name: "Tia", last_name: "Buyer", address1: "4 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
    });
    if (code) await api("POST", `${path}/discount_codes`, guest, { code });
    const pay = await api("GET", `${path}/payment_methods`, guest);
    await api("POST", `${path}/payments`, guest, { payment_method_id: pay.data[0].id });
    const ready = await api("GET", path, guest);
    return (await api("POST", `${path}/complete`, guest, { expected_total: ready.total })).order;
  };
  const totals = 'section[aria-label="Totals"]';
  const shown = () => page.eval((totals) => [...document.querySelectorAll(`${totals} dl > div`)].map((d) => [d.querySelector("dt").innerText, d.querySelector("dd").innerText]), totals);
  const cents = (text) => {
    const value = Math.round(Number(text.replace(/[^0-9.]/g, "")) * 100);
    return text.startsWith("−") ? -value : value;
  };
  const addsUp = async () => {
    const rows = await shown();
    const at = rows.findIndex(([label]) => label === "Total");
    assert.equal(rows.slice(0, at).reduce((sum, [, amount]) => sum + cents(amount), 0), cents(rows[at][1]), JSON.stringify(rows));
    return rows;
  };
  const order = await place("welcome10");
  await api("POST", `/admin/orders/${order.id}/fees`, staff, { label: "Handling", amount: { amount: "1.50" } });
  await page.goto(`${base}/orders/${order.id}`);
  await page.see("Sales 10%");
  await page.see("Amount due");
  const rows = await addsUp();
  assert.deepEqual(rows.map(([label]) => label), ["Subtotal", "Promotion (Welcome)", "Handling", "Sales 10%", "Total", "Amount due"]);
  assert.equal(rows[1][1], "−USD 3.60");
  assert.equal(rows.at(-1)[1], "USD 1.50");
  await checkLayouts("order-totals");
  await page.rewriting((req, body) => (req.url.endsWith(`/orders/${order.id}`)
    ? { ...body, fees: body.fees.map((f) => ({ ...f, label: "y".repeat(80) })) }
    : null));
  await page.reload();
  await page.see("y".repeat(80));
  await checkLayouts("long-totals");
  await page.rewriting(null);

  await page.goto(`${base}/promotions/${coupon.id}`);
  await page.see(used);
  await page.see("1 / 50");
  assert.equal(await page.disabled("Delete promotion"), undefined);
  await checkLayouts("promotion-used");

  await page.goto(taxes);
  await page.click("Prices include tax");
  await page.click("Save tax mode");
  await page.see("Tax mode saved.");
  assert.equal((await market()).tax_inclusive, true);
  const inclusive = await place();
  await page.goto(`${base}/orders/${inclusive.id}`);
  await page.see(`Includes USD ${inclusive.included_tax_total} tax`);
  assert.ok(!(await addsUp()).some(([label]) => label.startsWith("Sales")));
  await checkLayouts("order-inclusive");

  step("tax permissions and errors");
  await as(["read_settings"]);
  await page.goto(`${taxes}?tax_rate=new`);
  await page.see("Sales");
  await page.see("Prices include tax");
  const reader = await page.text();
  assert.ok(!reader.includes("Create tax") && !reader.includes("Save tax mode"));
  await page.click("Sales");
  await until("read-only rate", () => page.exists('section[aria-label="Tax rate"] dl'));
  assert.equal(await page.exists("#tax-rate-name"), false);
  await checkLayouts("tax-rate-read-only");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/tax_categories") ? { ...body, data: [] } : null));
  await page.goto(taxes);
  await page.see("No tax categories yet");
  await checkLayouts("tax-categories-empty");
  await page.rewriting(null);
  await loadFails("/markets", taxes, "Could not load the tax mode. Retry to view it.");
  await loadFails("/tax_rates", taxes, "Could not load tax rates. Retry to view them.");
  await loadFails("/tax_categories", taxes, "Could not load tax categories. Retry to view them.");
  await loadFails(`/tax_rates/${rate.id}`, `${taxes}?tax_rate=${rate.id}`, "Could not load this tax rate. Retry, or return to taxes.");
  await loadFails(`/tax_categories/${ceramics.id}`, `${taxes}?tax_category=${ceramics.id}`, "Could not load this tax category. Retry, or return to taxes.");

  step("delete tax setup");
  const extra = await api("POST", "/admin/tax_rates", staff, { name: "Extra", rate: "0.01" });
  await page.goto(`${taxes}?tax_rate=${extra.id}`);
  await remove("Delete tax rate", "New orders will stop using this tax rate. Existing orders keep their tax.");
  await page.see("Tax rate deleted.");
  await page.gone("Extra");
  await page.click("Pottery");
  await remove("Delete tax category", "This deletes the category and its tax rates. Products using it fall back to the default category.");
  await page.see("Tax category deleted.");
  await page.see("No tax rates yet");
  assert.equal((await api("GET", `/admin/products/${productId}`, staff)).tax_category_id, null);
  await page.click("Back to settings");
  await page.click("Taxes", "main");
  await page.see("No tax rates yet");
}

// A receiver on this machine that records each webhook it gets.
async function receiver() {
  const got = [];
  const server = createServer((req, res) => {
    const chunks = [];
    req.on("data", (chunk) => chunks.push(chunk));
    req.on("end", () => {
      got.push({ path: req.url, headers: req.headers, body: Buffer.concat(chunks).toString() });
      res.writeHead(204).end();
    });
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const close = () => new Promise((done) => {
    server.closeAllConnections();
    server.close(done);
  });
  return { url: `http://127.0.0.1:${server.address().port}`, got, close };
}

async function webhooks({ store, base }) {
  const hook = await receiver();
  try {
    await webhookFlows({ store, base, hook });
  } finally {
    await hook.close();
  }
}

async function webhookFlows({ store, base, hook }) {
  const staff = await staffHeaders(store);
  const url = `${base}/settings/webhooks`;
  const endpoints = async () => (await api("GET", "/admin/webhook_endpoints", staff)).data;
  const invalid = (selector) => until(`${selector} error`, () => page.exists(`${selector}[aria-invalid="true"]`));
  const create = () => page.click("Create webhook", 'form[aria-label="Create webhook"]');
  const confirm = async (label, message) => {
    await page.click(label);
    await page.see(message);
    await page.click(label, "dialog[open]");
  };
  const refuse = (verb, suffix, status, code, fields) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused", ...(fields && { fields }) } } }
    : null));
  const secret = () => page.eval(() => document.querySelector("#webhook-secret")?.innerText);
  const stored = (value) => page.eval((value) => [localStorage, sessionStorage].some((s) => Object.keys(s).some((k) => s.getItem(k).includes(value)))
    || location.href.includes(value) || JSON.stringify(history.state ?? "").includes(value), value);
  const copySecret = async (value) => {
    await page.eval(() => {
      const write = navigator.clipboard.writeText.bind(navigator.clipboard);
      navigator.clipboard.writeText = (text) => ((window.copied = text), write(text).catch(() => {}));
    });
    await page.click("Copy secret");
    await page.see("Copied");
    assert.equal(await page.eval(() => window.copied), value);
  };
  const signed = (hit, key) => {
    const stamp = hit.headers["x-ecom-webhook-timestamp"];
    assert.equal(hit.headers["x-ecom-webhook-signature"], createHmac("sha256", key).update(`${stamp}.${hit.body}`).digest("hex"));
  };
  const deliveries = 'section[aria-label="Deliveries"]';
  const rows = () => page.eval((scope) => [...document.querySelectorAll(`${scope} tbody tr`)].map((r) => r.innerText), deliveries);
  const settledRow = (count) => until("delivered event", async () => {
    const shown = await rows();
    if (shown.length === count && shown[0].includes("succeeded")) return shown;
    await page.click("Refresh deliveries", deliveries);
    return null;
  });
  const saveError = "Could not save this webhook. Fix the highlighted fields and save again.";
  const once = "Copy this signing secret now. It will not be shown again.";

  step("webhook list and create");
  await page.goto(`${base}/settings`);
  await page.see("Developer");
  await checkLayouts("settings-developer");
  await page.click("Webhooks", "main");
  await page.see("No webhooks yet");
  await page.see("Create a webhook to send signed store events to another service.");
  assert.equal(await accents(), 1);
  await checkLayouts("webhooks-empty", { mobile: true });
  await page.click("Create webhook");
  await page.see("Enter the HTTPS address that will receive events.");
  assert.equal(await accents(), 1);
  await create();
  await page.see(saveError);
  await invalid("#webhook-url");
  await page.fill("#webhook-url", "https://10.0.0.1/hook");
  await create();
  await until("blocked address", () => page.requests.some((r) => r.method === "POST" && r.url.endsWith("/webhook_endpoints")));
  await until("create settled", async () => (await page.disabled("Create webhook")) === false);
  await page.see("Enter a public HTTPS address.");
  await invalid("#webhook-url");
  await checkLayouts("webhook-form-error", { mobile: true });
  await page.fill("#webhook-name", "Warehouse");
  await page.fill("#webhook-url", `${hook.url}/warehouse`);
  await page.click("Orders (order.*)");
  await page.click("Fulfillments (fulfillment.*)");
  await refuse("POST", "/webhook_endpoints", 422, "invalid_subscription", { subscriptions: ["contains an invalid event"] });
  await create();
  await page.see("One of the events is not valid. Choose events from the list.");
  await invalid("#webhook-events");
  await page.intercepting(null);
  let open;
  const gate = new Promise((done) => (open = done));
  await page.rewriting(async (req) => {
    if (req.method === "POST" && req.url.endsWith("/webhook_endpoints")) await gate;
    return null;
  });
  await create();
  await page.see("Creating webhook");
  await page.see("Loading event types");
  open();
  await page.see(once);
  await page.rewriting(null);
  await page.see("Webhook saved.");
  const first = await secret();
  assert.match(first, /^whsec_/);
  assert.equal(await stored(first), false);
  await copySecret(first);
  await page.see("Warehouse");
  assert.equal(await page.path(), `/admin/${store}/settings/webhooks`);
  await checkLayouts("webhook-secret", { desktop: true, mobile: true });
  const [made] = await endpoints();
  assert.deepEqual(made.subscriptions, ["order.*", "fulfillment.*"]);
  await page.click("Hide secret");
  await page.gone(first);
  await page.click("Create webhook", "header");
  await page.fill("#webhook-url", `${hook.url}/warehouse`);
  await create();
  await page.see("Another webhook already uses this address.");
  await page.fill("#webhook-url", `${hook.url}/everything`);
  await create();
  await page.see(once);
  const other = (await endpoints()).find((e) => e.url.endsWith("/everything"));
  assert.deepEqual([other.name, other.subscriptions], [null, []]);
  await page.reload();
  await page.see("Unnamed webhook");
  assert.ok(!(await page.text()).includes("whsec_"));
  await checkLayouts("webhooks", { desktop: true });

  step("webhook detail and deliveries");
  const detail = `${url}/${made.id}`;
  await page.click("Warehouse");
  await page.see("No deliveries yet");
  await page.see("Send a test event to check that the endpoint responds.");
  assert.equal(await accents(), 1);
  await checkLayouts("webhook-detail-empty");
  await page.click("Send test event");
  await page.see("Test event queued.");
  const [hit] = await until("test event received", () => hook.got.length && hook.got);
  assert.equal(hit.path, "/warehouse");
  assert.equal(hit.headers["x-ecom-webhook-event"], "webhook.test");
  signed(hit, first);
  // The queued delivery's outcome shows without a manual refresh.
  const [row] = await until("delivered event", async () => {
    const shown = await rows();
    return shown.length === 1 && shown[0].includes("succeeded") && shown;
  });
  assert.ok(row.includes("webhook.test") && row.includes("204"));
  assert.equal(await page.disabled("Redeliver event"), undefined);
  await checkLayouts("webhook-detail", { desktop: true, mobile: true });

  const list = async () => (await api("GET", `/admin/webhook_endpoints/${made.id}/deliveries`, staff)).data;
  const [sent] = await list();
  // A real failure takes five attempts, so the list shows this delivery as failed.
  await page.rewriting((req, body) => (req.method === "GET" && new URL(req.url).pathname.endsWith(`/webhook_endpoints/${made.id}/deliveries`)
    ? { ...body, data: body.data.map((d) => (d.id === sent.id ? { ...d, status: "failed", response_code: 500, attempts: 5 } : d)) }
    : null));
  await page.click("Refresh deliveries");
  await page.see("Redeliver event");
  await checkLayouts("webhook-failed", { mobile: true });
  await refuse("POST", "/redeliver", 500, "internal_error");
  await page.click("Redeliver event");
  await page.see("Could not redeliver this event. Retry, or refresh the deliveries.");
  await page.intercepting(null);
  await page.rewriting((req, body) => (req.method === "GET" && new URL(req.url).pathname.endsWith(`/webhook_endpoints/${made.id}/deliveries`)
    ? { ...body, data: body.data.map((d) => (d.id === sent.id ? { ...d, status: "failed", response_code: 500, attempts: 5 } : d)) }
    : null));
  await page.reload();
  await page.click("Redeliver event");
  await page.see("Event queued again.");
  await page.rewriting(null);
  await settledRow(2);
  assert.equal((await list())[0].redelivery_of_id, sent.id);
  await until("redelivery received", () => hook.got.length === 2);

  step("edit, rotate, disable, and enable webhook");
  await page.click("Edit webhook");
  await until("webhook editor", async () => (await page.value("#webhook-name")) === "Warehouse");
  assert.equal(await accents(), 1);
  await page.fill("#webhook-url", "https://10.0.0.1/hook");
  await page.click("Save webhook");
  await page.see("Enter a public HTTPS address.");
  await page.click("Close form");
  await page.click("Edit webhook");
  await until("webhook editor reset", async () => (await page.value("#webhook-url")) === `${hook.url}/warehouse`);
  await page.fill("#webhook-name", "Warehouse sync");
  await page.click("Payments (payment.*)");
  await checkLayouts("webhook-edit");
  await page.click("Save webhook");
  await page.see("Webhook saved.");
  assert.equal(await page.exists("#webhook-name"), false);
  const edited = await api("GET", `/admin/webhook_endpoints/${made.id}`, staff);
  assert.deepEqual([edited.name, edited.subscriptions], ["Warehouse sync", ["order.*", "payment.*", "fulfillment.*"]]);

  const rotate = "The current secret stops working immediately, and your receiver must use the new one.";
  await page.click("Rotate secret");
  await page.see(rotate);
  await page.click("Keep secret", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  assert.equal(await secret(), undefined);
  await confirm("Rotate secret", rotate);
  await page.see("Signing secret rotated.");
  const second = await secret();
  assert.match(second, /^whsec_/);
  assert.notEqual(second, first);
  assert.equal(await stored(second), false);
  await copySecret(second);
  await checkLayouts("webhook-rotated", { mobile: true });
  await page.click("Send test event");
  await page.see("Test event queued.");
  await until("rotated event received", () => hook.got.length === 3);
  signed(hook.got[2], second);
  await settledRow(3);
  await page.click("Hide secret");
  await page.gone(second);

  await api("POST", `/admin/webhook_endpoints/${made.id}/disable`, staff, {});
  await page.click("Send test event");
  await page.see("Turn this webhook on first.");
  await page.see("This webhook is turned off and sends no events");
  await page.see("Turn it on to start delivering.");
  await checkLayouts("webhook-off", { desktop: true, mobile: true });
  await page.click("Enable webhook");
  await page.see("Webhook enabled.");
  await page.gone("This webhook is turned off and sends no events");
  const off = "New events will stop being sent to this endpoint.";
  await page.click("Disable webhook");
  await page.see(off);
  await page.click("Keep webhook on", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  assert.equal((await api("GET", `/admin/webhook_endpoints/${made.id}`, staff)).status, "active");
  await confirm("Disable webhook", off);
  await page.see("Webhook disabled.");
  await page.see("This webhook is turned off and sends no events");
  await page.click("Enable webhook");
  await page.see("Webhook enabled.");
  await refuse("POST", "/rotate_secret", 403, "access_denied");
  await confirm("Rotate secret", rotate);
  await page.see("You need permission to read every event this webhook sends.");
  await page.intercepting(null);

  step("webhook permissions and errors");
  await as(["read_webhooks"]);
  await page.goto(`${base}/settings`);
  await page.see("Developer");
  await page.goto(`${url}?new`);
  await page.see("Warehouse sync");
  assert.ok(!(await page.text()).includes("Create webhook"));
  await page.click("Warehouse sync");
  await until("read-only webhook", () => page.exists('section[aria-label="Webhook"] dl'));
  await page.see("webhook.test");
  const readOnly = await page.text();
  for (const label of ["Send test event", "Edit webhook", "Disable webhook", "Rotate secret", "Delete webhook", "Redeliver event"]) {
    assert.ok(!readOnly.includes(label), label);
  }
  await checkLayouts("webhook-read-only");
  await as(["read_products"]);
  page.requests.length = 0;
  await page.goto(url);
  await until("signed in", () => page.requests.some((r) => r.url.endsWith("/me")));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/webhook_endpoints")), false);
  await page.rewriting((req, body) => {
    const path = new URL(req.url).pathname;
    const long = "x".repeat(200);
    if (path.endsWith("/webhook_endpoints")) return { ...body, data: body.data.map((e) => ({ ...e, name: long, url: `https://${long}.example/${long}` })) };
    if (path.endsWith(`/webhook_endpoints/${made.id}`)) return { ...body, name: long, url: `https://${long}.example/${long}` };
    return null;
  });
  await page.goto(url);
  await page.see("x".repeat(200));
  await checkLayouts("webhooks-long");
  await page.goto(detail);
  await page.see("x".repeat(200));
  await checkLayouts("webhook-long");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/webhook_endpoints") && !req.url.includes("cursor=")
    ? { ...body, meta: { next_cursor: made.id, has_more: true } }
    : null));
  await page.goto(url);
  await page.click("Next page");
  await page.click("First page");
  await page.see("Warehouse sync");
  await page.rewriting(null);
  await loadFails("/webhook_endpoints", url, "Could not load webhooks. Retry, or sign in again if your session expired.");
  await loadFails(`/webhook_endpoints/${made.id}`, detail, "Could not load this webhook. Retry, or return to webhooks.");
  await loadFails(`/webhook_endpoints/${made.id}/deliveries`, detail, "Could not load deliveries. Retry to view them.");
  await page.goto(`${url}/00000000-0000-7000-8000-000000000000`);
  await page.see("This page does not exist.");

  step("delete webhook");
  await page.goto(detail);
  const gone = "This deletes the webhook and cancels its unfinished deliveries.";
  await refuse("DELETE", `/webhook_endpoints/${made.id}`, 500, "internal_error");
  await confirm("Delete webhook", gone);
  await page.see("Could not delete this webhook.");
  await page.intercepting(null);
  await confirm("Delete webhook", gone);
  await page.see("Webhook deleted.");
  await until("deleted flag dropped", async () => !(await page.path()).includes("?"));
  await page.gone("Warehouse sync");
  await page.click("Unnamed webhook");
  await page.see("All events");
  await confirm("Delete webhook", gone);
  await page.see("No webhooks yet");
  assert.deepEqual(await endpoints(), []);
  await page.click("Back to settings");
  await until("settings", async () => (await page.path()).endsWith("/settings"));
}

async function customers({ store, base, shopper, variant, method }) {
  const staff = await staffHeaders(store);
  const url = `${base}/customers`;
  const invalid = (selector) => until(`${selector} error`, () => page.exists(`${selector}[aria-invalid="true"]`));
  const focused = (id) => until(`focus on ${id}`, () => page.eval((id) => document.activeElement?.id === id, id));
  const create = () => page.click("Create customer", 'form[aria-label="Create customer"]');
  const confirm = async (label, message) => {
    await page.click(label);
    await page.see(message);
    await page.click(label, "dialog[open]");
  };
  const refuse = (verb, suffix, status, code) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));
  const search = async (term) => {
    await page.fill("#search", term);
    await page.click("Search customers");
  };
  const fillAddress = async (values) => {
    for (const [key, value] of Object.entries(values)) await page.fill(`#address-${key}`, value);
  };
  const book = 'section[aria-label="Addresses"]';
  const orders = 'section[aria-label="Orders"]';
  const entry = (title) => `${book} li[aria-label="${title}"]`;
  const saveError = "Could not save this customer. Fix the highlighted fields and save again.";
  const addressError = "Could not save this address. Fix the highlighted fields and save again.";
  const removeCustomer = "This deletes the customer's account, addresses, and store credit.";
  const removeAddress = "This removes the saved address from the address book. Past orders keep their copy.";
  const home = { label: "Home", first_name: "Mina", last_name: "Park", address1: "5 Elm", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "us" };

  step("customer list and create");
  await page.goto(`${base}/products`);
  await page.click("Customers", "nav");
  await page.see("No customers yet");
  await page.see("Create a customer here, or wait for shoppers to register on the storefront.");
  assert.equal(await accents(), 1);
  await checkLayouts("customers-empty", { mobile: true });
  await page.click("Create customer");
  await page.see("Enter the customer's email. Name and phone are optional.");
  await focused("customer-email");
  assert.equal(await accents(), 1);
  await create();
  await page.see(saveError);
  await invalid("#customer-email");
  await page.fill("#customer-email", "mina");
  await create();
  await page.see("Enter a valid email address.");
  await checkLayouts("customer-form-error", { mobile: true });
  await page.fill("#customer-email", "Mina@Example.com");
  let open;
  const gate = new Promise((done) => (open = done));
  await page.rewriting(async (req) => {
    if (req.method === "POST" && req.url.endsWith("/customers")) await gate;
    return null;
  });
  await create();
  await page.see("Creating customer");
  await page.see("Loading customer details");
  open();
  await page.see("Customer saved.");
  await page.rewriting(null);
  await until("customer route", async () => /customers\/[0-9a-f-]{36}$/.test(await page.path()));
  const [mina] = (await api("GET", "/admin/customers", staff)).data;
  assert.equal(mina.email, "mina@example.com");
  const detail = `${url}/${mina.id}`;
  const path = `/admin/customers/${mina.id}`;
  const saved = async () => (await api("GET", `${path}/addresses`, staff)).data;

  step("customer detail and profile");
  await page.see("This customer has no profile details");
  await page.see("Edit the customer to add a name or phone.");
  await page.see("Orders placed by this customer will appear here.");
  await page.see("No saved addresses");
  await page.see("Add an address to keep it on this customer's account.");
  assert.equal(await accents(), 1);
  assert.equal(await page.disabled("Delete customer"), false);
  await checkLayouts("customer-empty", { desktop: true, mobile: true });
  await page.click("Copy email");
  await page.see("Copied");

  const release = await hold(`/customers/${mina.id}`);
  await page.click("Edit customer");
  await release.held();
  await page.see("Loading customer details");
  await release();
  await focused("customer-email");
  assert.equal(await accents(), 1);
  await page.fill("#customer-email", "other@example.com");
  await page.see("Changing the email signs this customer out of the storefront.");
  await page.click("Close form");
  await focused("customer-header");
  await refuse("GET", `/customers/${mina.id}`, 500, "internal_error");
  await page.click("Edit customer");
  await page.see("Could not load this customer. Retry, or return to customers.");
  await checkLayouts("customer-editor-error");
  await page.intercepting(null);
  await page.click("Retry load");
  await until("editor reset", async () => (await page.value("#customer-email")) === "mina@example.com");
  await page.fill("#customer-first_name", "Mina");
  await page.fill("#customer-last_name", "Park");
  await page.fill("#customer-phone", "555-0142");
  await checkLayouts("customer-edit", { mobile: true });
  await refuse("PATCH", `/customers/${mina.id}`, 500, "internal_error");
  await page.click("Save customer");
  await page.see(saveError);
  await page.intercepting(null);
  await page.click("Save customer");
  await page.see("Customer saved.");
  await page.see("Mina Park");
  await page.gone("This customer has no profile details");
  assert.equal((await api("GET", path, staff)).phone, "555-0142");

  step("customer addresses");
  await page.click("Add address", book);
  await page.see("Enter the recipient and street address.");
  await page.see("The first saved address becomes the default.");
  await focused("address-label");
  assert.equal(await accents(), 1);
  await page.click("Save address");
  await page.see(addressError);
  await invalid("#address-address1");
  await invalid("#address-country_code");
  await checkLayouts("address-form-error");
  await fillAddress(home);
  await page.click("Save address");
  await page.see("Address saved.");
  await focused("customer-addresses");
  assert.ok(await page.eval((s) => document.querySelector(s).innerText.includes("Default"), entry("Home")));
  const [first] = await saved();
  assert.deepEqual([first.country_code, first.is_default_billing, first.is_default_shipping], ["US", true, true]);

  await page.click("Add address", book);
  await fillAddress({ ...home, label: "home", address1: "9 Oak" });
  await page.click("Save address");
  await page.see("Another address already uses this label. Choose another label.");
  await invalid("#address-label");
  await page.fill("#address-label", "Office");
  await page.click("Default address");
  await checkLayouts("address-form");
  await page.click("Save address");
  await page.see("Address saved.");
  const office = (await saved()).find((a) => a.label === "Office");
  assert.deepEqual([office.is_default_billing, office.is_default_shipping], [true, true]);
  assert.ok(!(await page.eval((s) => document.querySelector(s).innerText.includes("Default"), entry("Home"))));

  await page.click("Add address", book);
  await fillAddress({ ...home, label: "Office", address1: "9 Oak" });
  await page.click("Save address");
  await page.see("Address saved.");
  const kept = await saved();
  assert.equal(kept.length, 2);
  assert.equal(kept.find((a) => a.id === office.id).is_default_shipping, true);

  await page.click("Edit address Home");
  await until("address editor", async () => (await page.value("#address-city")) === "Austin");
  assert.equal(await page.eval(() => document.querySelector('button[aria-label="Edit address Office"]').disabled), true);
  await page.fill("#address-city", "Dallas");
  await page.fill("#address-address2", "Unit 2");
  await page.click("Save address");
  await page.see("Dallas, TX, 78701");
  await page.see("Unit 2");
  await checkLayouts("customer-detail", { desktop: true, mobile: true });

  await page.click("Delete address Office");
  await page.see(removeAddress);
  await page.click("Keep address", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  assert.equal((await saved()).length, 2);
  await refuse("DELETE", `/addresses/${office.id}`, 500, "internal_error");
  await page.click("Delete address Office");
  await page.click("Delete address", "dialog[open]");
  await page.see("Could not delete this address.");
  await page.intercepting(null);
  await page.click("Delete address Office");
  await page.click("Delete address", "dialog[open]");
  await page.see("Address deleted.");
  await page.gone("9 Oak");
  assert.equal((await saved())[0].is_default_shipping, true);

  const spare = await api("POST", `${path}/addresses`, staff, { ...home, label: "Spare" });
  await page.reload();
  await page.click("Edit address Spare");
  await until("spare editor", async () => (await page.value("#address-label")) === "Spare");
  await api("DELETE", `${path}/addresses/${spare.id}`, staff);
  await page.fill("#address-city", "Houston");
  await page.click("Save address");
  await page.see("This address no longer exists.");
  assert.equal(await page.exists(entry("Spare")), false);

  step("customer orders");
  const member = await api("POST", "/store/auth/register", shopper, { email: "buyer@example.com", password, first_name: "Bo", last_name: "Buyer" });
  const cart = await api("POST", "/store/carts", shopper, {});
  const buyer = { ...shopper, "x-ecom-cart-token": cart.token, authorization: `Bearer ${member.access_token}` };
  const cartPath = `/store/carts/${cart.id}`;
  await api("POST", `${cartPath}/associate`, buyer, {});
  await api("POST", `${cartPath}/items`, buyer, { variant_id: variant, quantity: 1 });
  await api("PATCH", cartPath, buyer, {
    email: "buyer@example.com",
    delivery_method_id: method,
    shipping_address: { first_name: "Bo", last_name: "Buyer", address1: "7 Pine", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
  });
  const pay = await api("GET", `${cartPath}/payment_methods`, buyer);
  await api("POST", `${cartPath}/payments`, buyer, { payment_method_id: pay.data[0].id });
  const ready = await api("GET", cartPath, buyer);
  const order = (await api("POST", `${cartPath}/complete`, buyer, { expected_total: ready.total })).order;
  const buyerUrl = `${url}/${member.customer_id}`;
  await until("customer metrics", async () => (await api("GET", `/admin/customers/${member.customer_id}`, staff)).orders_count === 1);
  await page.goto(buyerUrl);
  await page.see(order.number);
  await page.see("Last order");
  assert.equal(await page.eval((s) => document.querySelectorAll(`${s} tbody tr`).length, orders), 1);
  assert.equal(await page.disabled("Delete customer"), undefined);
  await checkLayouts("customer-orders", { desktop: true, mobile: true });
  await page.click(order.number, orders);
  await until("order detail", async () => (await page.path()).endsWith(`/orders/${order.id}`));
  await page.see("Pay later");

  // An order placed after the page loaded still blocks the delete.
  await page.rewriting((req, body) => (req.method === "GET" && req.url.endsWith(`/customers/${member.customer_id}`) ? { ...body, can_be_deleted: true } : null));
  await page.goto(buyerUrl);
  await page.see("Delete customer");
  await page.rewriting(null);
  await confirm("Delete customer", removeCustomer);
  await page.see("This customer has orders, so the account cannot be deleted.");
  assert.equal(await page.disabled("Delete customer"), undefined);
  await checkLayouts("customer-delete-refused");

  step("customer search and paging");
  await page.goto(url);
  await page.see("buyer@example.com");
  await page.see("2 items");
  await checkLayouts("customers", { desktop: true, mobile: true });
  await search("park");
  await page.gone("buyer@example.com");
  await page.see("mina@example.com");
  await search("nobody");
  await page.see("No matches for this search");
  assert.equal(await accents(), 1);
  await checkLayouts("customers-no-match");
  await search("x".repeat(257));
  await page.see("Enter a search of at most 256 characters.");
  await search("");
  await page.see("buyer@example.com");
  await page.click("Create customer", "header");
  await page.fill("#customer-email", "mina@example.com");
  await create();
  await page.see("Another customer already uses this email.");
  await invalid("#customer-email");
  await page.click("Close form");
  await until("form closed", async () => (await page.path()).endsWith("/customers"));
  for (let i = 0; i < 24; i++) await api("POST", "/admin/customers", staff, { email: `paging${i}@example.com` });
  await page.reload();
  await page.see("25 items");
  await page.click("Next page");
  await page.see("1 item");
  await page.see("mina@example.com");
  await page.click("First page");
  await page.see("25 items");
  await page.click("Next page");
  await page.see("1 item");
  await search("paging");
  await page.see("24 items");

  step("customer permissions and errors");
  page.requests.length = 0;
  await as(["read_customers"]);
  await page.goto(`${url}?new`);
  await page.see("paging23@example.com");
  assert.ok(!(await page.text()).includes("Create customer"));
  await page.goto(detail);
  await page.see("5 Elm");
  const readOnly = await page.text();
  for (const label of ["Edit customer", "Delete customer", "Add address", "Edit address", "Delete address"]) {
    assert.ok(!readOnly.includes(label), label);
  }
  assert.equal(await page.exists(orders), false);
  assert.equal(page.requests.some((r) => new URL(r.url).pathname.endsWith("/orders")), false);
  await checkLayouts("customer-read-only");
  await as(["read_products"]);
  page.requests.length = 0;
  await page.goto(detail);
  await until("signed in", () => page.requests.some((r) => r.url.endsWith("/me")));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/customers")), false);
  await page.rewriting((req, body) => {
    const at = new URL(req.url).pathname;
    const long = "x".repeat(200);
    const stretch = (c) => ({ ...c, email: `${long}@example.com`, full_name: long, phone: long });
    if (at.endsWith("/customers")) return { ...body, data: body.data.map(stretch) };
    if (at.endsWith(`/customers/${mina.id}`)) return stretch(body);
    if (at.endsWith(`/customers/${mina.id}/addresses`)) return { ...body, data: body.data.map((a) => ({ ...a, label: long, address1: long, city: long })) };
    return null;
  });
  await page.goto(url);
  await page.see("x".repeat(200));
  await checkLayouts("customers-long");
  await page.goto(detail);
  await page.see("x".repeat(200));
  await until("long address", () => page.exists(`${book} li`));
  await checkLayouts("customer-long");
  await page.rewriting(null);
  await loadFails("/customers", url, "Could not load customers. Retry, or sign in again if your session expired.");
  await loadFails(`/customers/${mina.id}`, detail, "Could not load this customer. Retry, or return to customers.");
  await loadFails("/orders", buyerUrl, "Could not load this customer's orders. Retry to view them.");
  await loadFails(`/customers/${mina.id}/addresses`, detail, "Could not load addresses. Retry to view them.");
  await page.goto(`${url}/00000000-0000-7000-8000-000000000000`);
  await page.see("This page does not exist.");

  step("delete customer");
  await page.goto(detail);
  await page.click("Delete customer");
  await page.see(removeCustomer);
  await page.click("Keep customer", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await refuse("DELETE", `/customers/${mina.id}`, 500, "internal_error");
  await confirm("Delete customer", removeCustomer);
  await page.see("Could not delete this customer.");
  await page.intercepting(null);
  await page.losing((req) => req.method === "DELETE" && req.url.endsWith(`/customers/${mina.id}`));
  await confirm("Delete customer", removeCustomer);
  await page.see("Customer deleted.");
  await page.losing(null);
  await until("deleted flag dropped", async () => !(await page.path()).includes("?"));
  await page.see("25 items");
  await page.gone("mina@example.com");
}

async function checkout(shopper, variant, patch) {
  const cart = await api("POST", "/store/carts", shopper, {});
  const guest = { ...shopper, "x-ecom-cart-token": cart.token };
  const path = `/store/carts/${cart.id}`;
  await api("POST", `${path}/items`, guest, { variant_id: variant, quantity: 1 });
  await api("PATCH", path, guest, { email: "pick@example.com", ...patch });
  const pay = await api("GET", `${path}/payment_methods`, guest);
  await api("POST", `${path}/payments`, guest, { payment_method_id: pay.data[0].id });
  const ready = await api("GET", path, guest);
  return (await api("POST", `${path}/complete`, guest, { expected_total: ready.total })).order;
}

async function digitalGoods({ store, base, shopper }) {
  const staff = await staffHeaders(store);
  const assets = 'section[aria-label="Digital assets"]';
  const downloads = 'section[aria-label="Downloads"]';
  const uploadError = "Could not upload this file. Choose another file or try again.";
  const selected = (selector) => page.eval((s) => document.querySelector(s)?.selectedOptions[0]?.text, selector);
  const refuse = (verb, suffix, status, code) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));
  const profiles = (await api("GET", "/admin/delivery_profiles", staff)).data;
  const digital = profiles.find((p) => p.kind === "digital");

  step("digital product");
  await page.goto(`${base}/products/new`);
  await page.fill("#name", "Glaze Guide");
  await page.fill("#price-0", "12.00");
  await until("delivery options", () => page.exists("#delivery-profile"));
  assert.equal(await selected("#delivery-profile"), "Physical item");
  assert.equal(await page.exists(assets), false);
  await page.choose("#delivery-profile", "Digital download");
  await page.see("Save the product to upload download files.");
  await checkLayouts("digital-new");
  await page.click("Save product");
  await until("saved product", async () => !(await page.path()).endsWith("/new"));
  const id = (await page.path()).split("/").pop();
  const url = `${base}/products/${id}`;
  const product = await api("GET", `/admin/products/${id}`, staff);
  assert.equal(product.delivery_profile_id, digital.id);
  const list = async () => (await api("GET", `/admin/products/${id}/digital_assets`, staff)).data;
  await page.see("No download files yet");
  await page.see("Choose a file for this variant. It is stored privately.");
  assert.equal(await selected("#delivery-profile"), "Digital download");
  assert.equal(await selected("#digital-variant"), "Default variant");
  await checkLayouts("digital-empty");

  const file = join(kernel.dir, "glaze-guide.pdf");
  writeFileSync(file, "%PDF-1.4 glaze guide");
  const big = join(kernel.dir, "big.pdf");
  writeFileSync(big, Buffer.alloc(6 * 1024 * 1024 + 1));
  await page.click("Upload download file");
  await page.see(uploadError);
  await page.see("Choose a file to upload.");
  await page.upload("#digital-file", big);
  await page.fill("#digital-limit", "0");
  await page.click("Upload download file");
  await page.see("Choose a file of 6 MB or less.");
  await until("limit error", () => page.exists('#digital-limit[aria-invalid="true"]'));
  await checkLayouts("digital-error");
  await page.upload("#digital-file", file);
  await page.fill("#digital-limit", "1");
  await refuse("POST", "/files", 500, "internal_error");
  await page.click("Upload download file");
  await until("upload refused", () => page.eval((a) => document.querySelector(`${a} form .banner`)?.innerText.startsWith("Could not upload"), assets));
  await page.intercepting(null);
  page.requests.length = 0;
  await page.click("Upload download file");
  await page.see("Download file added.");
  assert.ok(page.requests.some((r) => r.method === "POST" && r.url.endsWith("/files?visibility=private")));
  assert.equal(page.requests.some((r) => r.method === "POST" && r.url.endsWith("/files")), false);
  const [asset] = await list();
  assert.equal(asset.filename, "glaze-guide.pdf");
  assert.equal(asset.authorized_clicks, 1);
  assert.equal(await page.value("#digital-limit"), "");
  await checkLayouts("digital-assets", { desktop: true, mobile: true });

  const extra = join(kernel.dir, "extra.txt");
  writeFileSync(extra, "extra");
  await page.upload("#digital-file", extra);
  await page.click("Upload download file");
  await until("second asset", () => page.exists('li[aria-label="extra.txt"]'));
  await page.click("Remove download file", 'li[aria-label="extra.txt"]');
  await page.see("Buyers will lose access to this file.");
  await page.click("Keep download file", "dialog[open]");
  await until("dialog closed", async () => !(await page.exists("dialog[open]")));
  await refuse("DELETE", `/digital_assets/${(await list()).find((a) => a.filename === "extra.txt").id}`, 500, "internal_error");
  await page.click("Remove download file", 'li[aria-label="extra.txt"]');
  await page.click("Remove download file", "dialog[open]");
  await page.see("Could not remove this download file.");
  await page.intercepting(null);
  await page.click("Remove download file", 'li[aria-label="extra.txt"]');
  await page.click("Remove download file", "dialog[open]");
  await page.see("Download file removed.");
  assert.equal((await list()).length, 1);

  await page.choose("#delivery-profile", "Physical item");
  await until("assets hidden", async () => !(await page.exists(assets)));
  await page.choose("#delivery-profile", "Digital download");
  await until("assets back", () => page.exists('li[aria-label="glaze-guide.pdf"]'));
  await loadFails("/delivery_profiles", url, "Could not load tax and delivery options. Retry to change them.");
  await loadFails(`/products/${id}/digital_assets`, url, "Could not load download files. Retry to view them.");
  await as(["read_products"]);
  await page.goto(url);
  await until("read-only assets", () => page.exists('li[aria-label="glaze-guide.pdf"]'));
  assert.equal(await page.eval(() => document.querySelector("#delivery-profile").disabled), true);
  assert.equal(await page.disabled("Remove download file"), undefined);
  assert.equal(await page.exists("#digital-file"), false);
  await page.rewriting(null);

  step("order downloads");
  await api("POST", `/admin/products/${id}/activate`, staff, {});
  const order = await checkout(shopper, product.default_variant_id, {});
  const orderUrl = `${base}/orders/${order.id}`;
  const links = async () => (await api("GET", `/admin/digital_links?filter[order_id][eq]=${order.id}`, staff)).data;
  await page.goto(orderUrl);
  await page.see("No downloads issued yet");
  await page.see("Deliver downloads");
  await checkLayouts("downloads-empty");
  await page.click("Capture payment", 'section[aria-label="Payment"]');
  await page.click("Capture payment", 'form[aria-label="Capture payment"]');
  await page.click("Capture payment", "dialog[open]");
  await until("downloads issued", () => page.exists(`${downloads} li`), 20000);
  await page.see("0 / 1");
  const [link] = await links();
  const res = await fetch(`${kernel.origin}/api/v1/store/digital_links/${link.token}`, { headers: shopper, redirect: "manual" });
  assert.equal(res.status, 302);
  await page.reload();
  await page.see("1 / 1");
  await page.see("limit reached");
  assert.ok(!(await page.text()).includes(link.token));
  await checkLayouts("downloads", { desktop: true, mobile: true });
  await refuse("POST", "/reset", 500, "internal_error");
  await page.click("Reset download");
  await page.see("Could not reset this download.");
  await checkLayouts("downloads-error");
  await page.intercepting(null);
  await page.click("Reset download");
  await page.see("Download reset.");
  await page.see("0 / 1");
  assert.equal((await links())[0].access_counter, 0);
  await loadFails("/digital_links", orderUrl, "Could not load download links. Retry to view them.");
  await as(["read_orders"]);
  await page.goto(orderUrl);
  await page.see("0 / 1");
  assert.equal(await page.disabled("Reset download"), undefined);
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/digital_links")
    ? { ...body, data: body.data.map((l) => ({ ...l, filename: "x".repeat(200) })) }
    : null));
  await page.goto(orderUrl);
  await page.see("x".repeat(200));
  await checkLayouts("downloads-long");
  await page.rewriting(null);
}

async function pickup({ store, base, shopper }) {
  const staff = await staffHeaders(store);
  const url = `${base}/settings/stock-locations`;
  const locations = async () => (await api("GET", "/admin/stock_locations", staff)).data;
  const saveError = "Could not save this stock location. Fix the highlighted fields and save again.";
  const create = () => page.click("Create stock location", 'form[aria-label="Create stock location"]');
  const refuse = (verb, suffix, status, code) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));

  step("pickup without locations");
  const delivery = `${base}/settings/delivery`;
  await page.goto(`${delivery}?new`);
  await page.click("Store pickup");
  await page.see("No pickup locations yet");
  assert.equal(await page.exists("#method-zone"), false);
  await checkLayouts("pickup-no-locations");
  await page.click("Stock locations", "main");
  await until("locations", async () => (await page.path()).endsWith("/settings/stock-locations"));

  step("stock locations");
  const home = (await locations()).find((l) => l.is_default);
  await page.see(home.name);
  assert.equal(await accents(), 1);
  await checkLayouts("stock-locations", { desktop: true, mobile: true });
  await page.click(home.name);
  await page.see("The default stock location stays active and cannot be deleted.");
  assert.equal(await page.disabled("Delete stock location"), undefined);
  assert.equal(await page.eval(() => [...document.querySelectorAll("label.check")].find((l) => l.innerText.trim() === "Active").querySelector("input").matches(":disabled")), true);
  await page.click("Close form");

  await page.click("Create stock location");
  await page.see("Name this location and enter its address.");
  await create();
  await page.see(saveError);
  await page.click("Close form");
  await until("form closed", async () => !(await page.exists("#location-name")));
  await page.click("Create stock location");
  await page.fill("#location-name", "Front Counter");
  await page.click("Store", "form");
  await page.fill("#location-address1", "5 Main");
  await page.fill("#location-city", "Austin");
  await page.fill("#location-country_code", "us");
  assert.equal(await page.exists("#location-instructions"), false);
  await page.click("Offer pickup");
  await page.fill("#location-instructions", "Ask at the counter.");
  assert.equal(await accents(), 1);
  await checkLayouts("stock-location-form", { desktop: true, mobile: true });
  await page.fill("#location-country_code", "USA");
  await create();
  await page.see("Enter a two-letter country code, such as US.");
  await checkLayouts("stock-location-error");
  await page.fill("#location-country_code", "us");
  await page.fill("#location-name", home.name);
  await create();
  await page.see("That name is already in use. Choose another name.");
  await page.fill("#location-name", "Front Counter");
  await create();
  await page.see("Stock location saved.");
  await until("pickup offered", () => page.eval(() => [...document.querySelectorAll("td")].some((td) => td.innerText === "Offered")));
  const counter = (await locations()).find((l) => l.name === "Front Counter");
  assert.equal(counter.kind, "store");
  assert.equal(counter.country_code, "US");
  assert.equal(counter.pickup_enabled, true);
  assert.equal(counter.pickup_instructions, "Ask at the counter.");

  await page.click("Front Counter");
  await until("location editor", async () => (await page.value("#location-instructions")) === "Ask at the counter.");
  await page.fill("#location-postal_code", "78701");
  await page.click("Save stock location");
  await page.see("Stock location saved.");
  assert.equal((await api("GET", `/admin/stock_locations/${counter.id}`, staff)).postal_code, "78701");
  await api("PATCH", `/admin/stock_locations/${counter.id}`, staff, { active: false });
  await page.reload();
  await until("closed pickup", () => page.eval(() => [...document.querySelectorAll("td")].some((td) => td.innerText === "Not offered")));
  assert.equal(await page.eval(() => [...document.querySelectorAll("td")].some((td) => td.innerText === "Offered")), false);
  await api("PATCH", `/admin/stock_locations/${counter.id}`, staff, { active: true });
  await page.reload();
  await until("pickup offered again", () => page.eval(() => [...document.querySelectorAll("td")].some((td) => td.innerText === "Offered")));

  await page.fill("#search", "nothing");
  await page.click("Search stock locations");
  await page.see("No matches for this search");
  await checkLayouts("stock-locations-no-match");
  await page.fill("#search", "austin");
  await page.click("Search stock locations");
  await page.see("Front Counter");

  step("pickup method");
  await page.goto(`${delivery}?new`);
  await page.fill("#method-name", "Collect in store");
  await page.click("Store pickup");
  await page.fill("#method-amount", "0");
  await page.click("Front Counter");
  await checkLayouts("pickup-method-form", { desktop: true, mobile: true });
  await page.click("Front Counter");
  await page.click("Create delivery method", "form");
  await page.see("Choose from 1 to 100 pickup locations.");
  await checkLayouts("pickup-method-error");
  await page.click("Front Counter");
  await page.click("Create delivery method", "form");
  await page.see("Delivery method saved.");
  const method = (await api("GET", "/admin/delivery_methods", staff)).data.find((m) => m.name === "Collect in store");
  assert.equal(method.fulfillment_type, "pickup");
  assert.deepEqual(method.stock_location_ids, [counter.id]);
  const methodUrl = `${delivery}/methods/${method.id}`;
  await page.click("Collect in store");
  await until("pickup editor", () => page.eval(() => [...document.querySelectorAll("label.check")].some((l) => l.innerText.trim() === "Front Counter" && l.querySelector("input").checked)));
  await page.click("Shipping", "form");
  await until("zone shown", () => page.exists("#method-zone"));
  await page.click("Store pickup", "form");
  await page.click("Save delivery method");
  await page.see("Delivery method saved.");
  assert.deepEqual((await api("GET", `/admin/delivery_methods/${method.id}`, staff)).stock_location_ids, [counter.id]);
  await checkLayouts("pickup-method");
  await loadFails("/stock_locations", methodUrl, "Could not load stock locations. Retry to view them.");
  await as(["read_delivery_methods", "write_delivery_methods"]);
  await page.goto(methodUrl);
  await page.see("You need access to inventory to choose pickup locations.");
  await as(["read_delivery_methods", "read_stock"]);
  await page.goto(methodUrl);
  await page.see("Front Counter");
  await page.rewriting(null);

  step("pickup order");
  const tote = await api("POST", "/admin/products", staff, { name: "Tote", price: { amount: "20.00", currency: "USD" } });
  await api("POST", `/admin/products/${tote.id}/activate`, staff, {});
  await api("POST", "/admin/stock_levels/bulk_upsert", staff, { stock_levels: [{ variant_id: tote.default_variant_id, stock_location_id: counter.id, count_on_hand: 3 }] });
  const order = await checkout(shopper, tote.default_variant_id, { delivery_method_id: method.id, preferred_stock_location_id: counter.id });
  await page.goto(`${base}/orders/${order.id}`);
  await page.see("Mark ready for pickup");
  assert.equal(await page.exists('section[aria-label="Downloads"]'), false);
  await page.click("Mark ready for pickup", ".page-header");
  await page.see("Choose how many units of each item are going out.");
  assert.equal(await page.exists("#carrier"), false);
  await page.click("Mark ready for pickup", 'form[aria-label="Mark ready for pickup"]');
  await page.see("Mark picked up");
  await checkLayouts("pickup-order");

  step("stock location permissions and errors");
  await as(["read_stock"]);
  await page.goto(`${url}?edit=${counter.id}`);
  await page.see("Ask at the counter.");
  assert.equal(await page.exists("#location-name"), false);
  assert.ok(!(await page.text()).includes("Create stock location"));
  await checkLayouts("stock-location-read-only");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/stock_locations") ? { ...body, data: [] } : null));
  await page.goto(url);
  await page.see("No stock locations yet");
  assert.equal(await accents(), 1);
  await checkLayouts("stock-locations-empty");
  await page.rewriting((req, body) => (new URL(req.url).pathname.endsWith("/stock_locations")
    ? { ...body, data: body.data.map((l) => ({ ...l, name: "x".repeat(200), city: "y".repeat(200) })) }
    : null));
  await page.goto(url);
  await page.see("x".repeat(200));
  await checkLayouts("stock-locations-long");
  await page.rewriting(null);
  await loadFails("/stock_locations", url, "Could not load stock locations. Retry to view them.");
  await loadFails(`/stock_locations/${counter.id}`, `${url}?edit=${counter.id}`, "Could not load this stock location. Retry, or return to stock locations.");

  step("delete stock location");
  await api("DELETE", `/admin/delivery_methods/${method.id}`, staff);
  await page.goto(`${url}?edit=${counter.id}`);
  await refuse("DELETE", `/stock_locations/${counter.id}`, 500, "internal_error");
  await page.click("Delete stock location");
  await page.see("This removes the location and its stock levels. Move any stock you still hold first.");
  await page.click("Delete stock location", "dialog[open]");
  await page.see("Could not delete this stock location.");
  await page.intercepting(null);
  await page.click("Delete stock location");
  await page.click("Delete stock location", "dialog[open]");
  await page.see("Stock location deleted.");
  await page.gone("Front Counter");
}

async function loyalty({ store, base, shopper }) {
  const staff = await staffHeaders(store);
  const cards = `${base}/loyalty/gift-cards`;
  const credits = `${base}/loyalty/store-credits`;
  const refuse = (verb, suffix, status, code) => page.intercepting((req) => (req.method === verb && new URL(req.url).pathname.endsWith(suffix)
    ? { status, body: { error: { code, message: "refused" } } }
    : null));
  await page.rewriting(null);

  step("gift cards");
  await page.goto(`${base}/products`);
  await page.click("Gift cards", "nav");
  await page.see("No gift cards yet");
  await page.see("Issue a gift card to give someone a code they can spend at checkout.");
  assert.equal(await accents(), 1);
  await checkLayouts("gift-cards-empty", { mobile: true });
  await page.click("Issue gift card");
  await page.see("Enter the card value. Leave the code blank to generate one.");
  await page.click("Issue gift card", 'form[aria-label="Issue gift card"]');
  await page.see("Could not save this gift card. Fix the highlighted fields and save again.");
  await checkLayouts("gift-card-error", { mobile: true });
  await page.fill("#gift-amount", "25");
  await page.fill("#gift-code", "HOLIDAY");
  await page.click("Issue gift card", 'form[aria-label="Issue gift card"]');
  await page.see("Gift card saved.");
  await until("gift card detail", async () => (await page.path()).includes("edit="));
  await page.see("holiday");
  await page.see("Copy code");
  await page.see("No usage recorded yet");
  const [holiday] = (await api("GET", "/admin/gift_cards?filter[search][contains]=HOLIDAY", staff)).data;
  assert.equal(holiday.code, "holiday");
  await checkLayouts("gift-card-detail", { desktop: true });
  await page.click("Edit gift card");
  await page.fill("#gift-amount", "30");
  await page.click("Save gift card");
  await page.see("Gift card saved.");
  assert.equal((await api("GET", `/admin/gift_cards/${holiday.id}`, staff)).amount, "30.00");
  await page.click("Cancel gift card");
  await page.see("The remaining balance on this gift card can no longer be spent. This cannot be undone.");
  await page.click("Keep gift card", "dialog[open]");
  await page.click("Cancel gift card");
  await page.click("Cancel gift card", "dialog[open]");
  await page.see("Gift card canceled.");
  await page.see("canceled");
  assert.equal(await page.disabled("Edit gift card"), undefined);
  await page.click("Delete gift card");
  await page.see("This permanently deletes the unused gift card.");
  await page.click("Delete gift card", "dialog[open]");
  await page.see("Gift card deleted.");
  await page.see("No gift cards yet");

  await page.click("Issue gift card");
  await page.fill("#gift-amount", "8");
  await page.losing((req) => req.method === "POST" && req.url.endsWith("/gift_cards"));
  await page.click("Issue gift card", 'form[aria-label="Issue gift card"]');
  await page.see("Could not save this gift card. Fix the highlighted fields and save again.");
  await page.losing(null);
  await page.click("Issue gift card", 'form[aria-label="Issue gift card"]');
  await page.see("Copy code");
  assert.equal((await api("GET", "/admin/gift_cards", staff)).data.length, 1);
  const spend = (await api("GET", "/admin/gift_cards", staff)).data[0];
  await checkLayouts("gift-cards", { desktop: true, mobile: true });
  await refuse("POST", `/gift_cards/${spend.id}/cancel`, 422, "cannot_change_once_used");
  await page.goto(`${cards}?edit=${spend.id}`);
  await page.click("Cancel gift card");
  await page.click("Cancel gift card", "dialog[open]");
  await page.see("This gift card has been used, so it cannot be changed this way.");
  await page.intercepting(null);

  step("store credit");
  await page.click("Store credit", "nav");
  await page.see("No store credit issued yet");
  await page.see("Issue store credit to a customer so they can use it at checkout.");
  await checkLayouts("store-credit-empty", { desktop: true });
  await page.click("Issue store credit");
  await page.see("Choose a customer and enter an amount. Add a note to record why it was issued.");
  await page.click("Issue store credit", 'form[aria-label="Issue store credit"]');
  await page.see("Could not issue store credit. Check the customer and amount and try again.");
  await page.fill("#loyalty-customer", "buyer");
  await until("customer match", () => page.exists('ul[aria-label="Matching customers"] button'));
  await page.click("buyer@example.com");
  await page.fill("#credit-amount", "12");
  await page.fill("#credit-memo", "Sorry");
  await page.click("Issue store credit", 'form[aria-label="Issue store credit"]');
  await page.see("Store credit saved.");
  await page.see("buyer@example.com");
  await page.see("Sorry");
  const buyer = (await api("GET", "/admin/customers?filter[search][contains]=buyer", staff)).data[0];
  await page.goto(`${base}/customers/${buyer.id}`);
  await page.see("Store credit");
  await page.see("Sorry");
  await checkLayouts("customer-credit", { mobile: true });
  await page.click("Issue store credit");
  await page.see("buyer@example.com");
  await page.fill("#credit-amount", "4");
  await page.click("Issue store credit", 'form[aria-label="Issue store credit"]');
  await page.see("Store credit saved.");
  await page.goto(`${base}/customers/${buyer.id}`);
  await page.see("USD 4.00");
  await page.click("Delete store credit");
  await page.see("This removes the unused store credit from the customer.");
  await page.click("Delete store credit", "dialog[open]");
  await page.see("Store credit deleted.");
  await page.goto(`${credits}?new&customer=00000000-0000-4000-8000-000000000000`);
  await page.see("Could not load this customer. Retry, or return to store credit.");
  await page.see("Retry load");
  assert.equal((await page.text()).includes("Loading store credit form"), false);
  await checkLayouts("store-credit-customer-error", { desktop: true, mobile: true });
  await page.click("Close form");
  await page.see("Sorry");

  step("held gift card cancel");
  const held = await api("POST", "/admin/gift_cards", staff, { amount: "8" });
  const holdCart = await api("POST", "/store/carts", shopper, {});
  const holder = { ...shopper, "x-ecom-cart-token": holdCart.token };
  const holdMug = await api("POST", "/admin/products", staff, { name: "Hold mug", price: { amount: "20.00", currency: "USD" } });
  await api("POST", `/admin/products/${holdMug.id}/activate`, staff, {});
  const holdAt = (await api("GET", "/admin/stock_locations", staff)).data[0];
  await api("POST", "/admin/stock_levels/bulk_upsert", staff, { stock_levels: [{ variant_id: holdMug.default_variant_id, stock_location_id: holdAt.id, count_on_hand: 2 }] });
  await api("POST", `/store/carts/${holdCart.id}/items`, holder, { variant_id: holdMug.default_variant_id, quantity: 1 });
  await api("POST", `/store/carts/${holdCart.id}/discount_codes`, holder, { code: held.code });
  await page.goto(`${cards}?edit=${held.id}`);
  await page.see(held.code);
  assert.equal(await page.disabled("Edit gift card"), undefined);
  await page.see("Cancel gift card");
  await checkLayouts("gift-card-held", { desktop: true, mobile: true });
  await page.click("Cancel gift card");
  await page.click("Cancel gift card", "dialog[open]");
  await page.see("Gift card canceled.");

  step("order stored value");
  const ware = await api("POST", "/admin/products", staff, { name: "Gift mug", price: { amount: "20.00", currency: "USD" } });
  await api("POST", `/admin/products/${ware.id}/activate`, staff, {});
  const home = (await api("GET", "/admin/stock_locations", staff)).data.find((l) => l.is_default) || (await api("GET", "/admin/stock_locations", staff)).data[0];
  await api("POST", "/admin/stock_levels/bulk_upsert", staff, { stock_levels: [{ variant_id: ware.default_variant_id, stock_location_id: home.id, count_on_hand: 2 }] });
  const cart = await api("POST", "/store/carts", shopper, {});
  const guest = { ...shopper, "x-ecom-cart-token": cart.token };
  const cartPath = `/store/carts/${cart.id}`;
  await api("POST", `${cartPath}/items`, guest, { variant_id: ware.default_variant_id, quantity: 1 });
  const delivery = await api("GET", "/store/delivery_methods", guest);
  await api("PATCH", cartPath, guest, {
    email: "gift@example.com",
    delivery_method_id: delivery.data[0].id,
    shipping_address: {
      first_name: "Gift", last_name: "Buyer", address1: "1 Main",
      city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US",
    },
  });
  await api("POST", `${cartPath}/discount_codes`, guest, { code: spend.code });
  const pay = await api("GET", `${cartPath}/payment_methods`, guest);
  await api("POST", `${cartPath}/payments`, guest, { payment_method_id: pay.data[0].id });
  const ready = await api("GET", cartPath, guest);
  const order = (await api("POST", `${cartPath}/complete`, guest, { expected_total: ready.total })).order;
  await page.goto(`${base}/orders/${order.id}`);
  await page.see("Gift card applied");
  const detail = await api("GET", `/admin/orders/${order.id}`, staff);
  assert.equal(detail.gift_card_total, "8.00");
  if (!/^0+(\.0+)?$/.test(detail.amount_due)) await page.see("Amount due");
  await checkLayouts("order-gift-card", { desktop: true });

  step("loyalty permissions and errors");
  await as(["read_gift_cards"]);
  await page.goto(`${cards}?new`);
  await page.see(spend.code);
  assert.ok(!(await page.text()).includes("Issue gift card"));
  await as(["read_store_credits"]);
  await page.goto(credits);
  await page.see("Sorry");
  assert.ok(!(await page.text()).includes("Issue store credit"));
  await as(["read_products"]);
  page.requests.length = 0;
  await page.goto(cards);
  await until("signed in", () => page.requests.some((r) => r.url.endsWith("/me")));
  await page.settled();
  assert.equal(page.requests.some((r) => r.url.includes("/gift_cards")), false);
  await page.rewriting(null);
  await loadFails("/gift_cards", cards, "Could not load gift cards. Retry, or sign in again if your session expired.");
  await loadFails("/store_credits", credits, "Could not load store credit. Retry, or sign in again if your session expired.");
}

async function returnsFlow({ store, base, shopper }) {
  const staff = await staffHeaders(store);
  const card = 'section[aria-label="Returns"]';
  const product = await api("POST", "/admin/products", staff, { name: "Return mug", price: { amount: "18.00", currency: "USD" } });
  await api("POST", `/admin/products/${product.id}/activate`, staff, {});
  const home = (await api("GET", "/admin/stock_locations", staff)).data.find((location) => location.is_default);
  await api("POST", "/admin/stock_levels/bulk_upsert", staff, {
    stock_levels: [{ variant_id: product.default_variant_id, stock_location_id: home.id, count_on_hand: 6 }],
  });
  const place = async (email, auth = {}) => {
    const cart = await api("POST", "/store/carts", shopper, {});
    const guest = { ...shopper, ...auth, "x-ecom-cart-token": cart.token };
    const path = `/store/carts/${cart.id}`;
    await api("POST", `${path}/items`, guest, { variant_id: product.default_variant_id, quantity: 2 });
    const methods = await api("GET", "/store/delivery_methods", guest);
    await api("PATCH", path, guest, {
      email,
      delivery_method_id: methods.data.find((method) => method.fulfillment_type !== "digital").id,
      shipping_address: { first_name: "Return", last_name: "Buyer", address1: "3 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
    });
    const pay = await api("GET", `${path}/payment_methods`, guest);
    await api("POST", `${path}/payments`, guest, { payment_method_id: pay.data[0].id });
    const ready = await api("GET", path, guest);
    const order = (await api("POST", `${path}/complete`, guest, { expected_total: ready.total })).order;
    const payment = (await api("GET", `/admin/orders/${order.id}/payments`, staff)).data[0];
    await api("POST", `/admin/orders/${order.id}/payments/${payment.id}/capture`, staff, { amount: payment.amount });
    const fulfillment = (await api("GET", `/admin/orders/${order.id}/fulfillments`, staff)).data[0];
    await api("POST", `/admin/orders/${order.id}/fulfillments/${fulfillment.id}/fulfill`, staff, { tracking_number: "RET1" });
    return order;
  };
  const onHand = async () => (await api("GET", "/admin/stock_levels", staff)).data
    .find((level) => level.variant_id === product.default_variant_id && level.stock_location_id === home.id).count_on_hand;

  step("returns on order detail");
  const waiting = await place("return@example.com");
  // Leave this second order unfulfilled so Create return stays closed.
  const openCart = await api("POST", "/store/carts", shopper, {});
  const openGuest = { ...shopper, "x-ecom-cart-token": openCart.token };
  const openPath = `/store/carts/${openCart.id}`;
  await api("POST", `${openPath}/items`, openGuest, { variant_id: product.default_variant_id, quantity: 1 });
  const openMethods = await api("GET", "/store/delivery_methods", openGuest);
  await api("PATCH", openPath, openGuest, {
    email: "waiting@example.com",
    delivery_method_id: openMethods.data.find((method) => method.fulfillment_type !== "digital").id,
    shipping_address: { first_name: "Wait", last_name: "Buyer", address1: "3 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
  });
  const openPay = await api("GET", `${openPath}/payment_methods`, openGuest);
  await api("POST", `${openPath}/payments`, openGuest, { payment_method_id: openPay.data[0].id });
  const openReady = await api("GET", openPath, openGuest);
  const unshipped = (await api("POST", `${openPath}/complete`, openGuest, { expected_total: openReady.total })).order;
  await page.goto(`${base}/orders/${unshipped.id}`);
  await page.see("Nothing on this order can be returned yet.");
  assert.equal((await page.text()).includes("Create return"), false);
  await checkLayouts("return-nothing-yet", { desktop: true, mobile: true });

  const order = waiting;
  const url = `${base}/orders/${order.id}`;
  const before = await onHand();
  await page.goto(url);
  await page.see("No returns on this order");
  await page.see("Create a return when a customer sends items back.");
  await checkLayouts("returns-empty", { desktop: true, mobile: true });
  await loadFails("/returns", url, "Could not load returns. Retry to manage them.");
  await page.see("No returns on this order");

  await page.intercepting((req) => (req.method === "GET" && new URL(req.url).pathname.endsWith("/fulfillments")
    ? { status: 500, body: { error: { code: "internal_error", message: "boom" } } }
    : null));
  await page.reload();
  await page.see("Could not load fulfillments. Retry to manage shipping for this order.");
  await page.see("No returns on this order");
  await page.see("Create return");
  await page.click("Create return", card);
  await page.see("Could not create this return. Check the quantities and try again.");
  await checkLayouts("return-fulfillment-load-error", { desktop: true, mobile: true });
  await page.intercepting(null);
  await page.click("Close form");
  await page.reload();
  await page.see("Create return");

  await page.intercepting((req) => (req.method === "GET" && new URL(req.url).pathname.endsWith("/fulfillments")
    ? { status: 500, body: { error: { code: "internal_error", message: "boom" } } }
    : null));
  await page.click("Create return", card);
  await page.see("Could not create this return. Check the quantities and try again.");
  await checkLayouts("return-create-load-error", { desktop: true, mobile: true });
  await page.intercepting(null);
  await page.click("Close form");

  await page.intercepting((req) => (req.method === "GET" && new URL(req.url).pathname.endsWith("/return_reasons")
    ? { status: 500, body: { error: { code: "internal_error", message: "boom" } } }
    : null));
  await page.click("Create return", card);
  await page.see("Could not create this return. Check the quantities and try again.");
  await page.see("Retry load");
  assert.equal((await page.text()).includes("Reason (optional)"), false);
  await checkLayouts("return-reason-load-error", { desktop: true, mobile: true });
  await page.intercepting(null);
  await page.click("Close form");

  await page.click("Create return", card);
  await page.see("Choose the shipped items and quantities coming back.");
  await page.see("Reason (optional)");
  await checkLayouts("return-create", { mobile: true });
  const qty = `#return-qty-${(await api("GET", `/admin/orders/${order.id}/fulfillments`, staff)).data[0].items[0].id}`;
  await page.fill(qty, "9");
  await page.click("Create return", 'form[aria-label="Create return"]');
  await page.see("That is more than you can return. Lower the quantity.");
  await page.fill(qty, "2");
  await page.click("Create return", 'form[aria-label="Create return"]');
  await page.see("Return created.");
  await page.see("requested");
  await checkLayouts("return-requested", { desktop: true, mobile: true });

  await page.click("Cancel return", card);
  await page.see("This closes the return request without a refund.");
  await page.click("Keep return", "dialog[open]");
  await page.click("Approve return", card);
  await page.see("Return approved.");
  await page.see("approved");

  await page.click("Receive items", card);
  await page.see("Record what arrived and whether each item can go back into stock.");
  await checkLayouts("return-receive", { mobile: true });
  const receiveQty = `#receive-qty-${(await api("GET", `/admin/orders/${order.id}/returns`, staff)).data[0].lines[0].id}`;
  await page.fill(receiveQty, "1");
  await page.click("Receive items", 'form[aria-label="Receive items"]');
  await page.see("Return received.");
  await page.see("units went back into stock.");
  await until("restocked", async () => (await onHand()) === before + 1);
  await page.see("received");
  await page.see("Receive items");
  await checkLayouts("return-partial", { desktop: true, mobile: true });
  await page.click("Receive items", card);
  await page.click("Receive items", 'form[aria-label="Receive items"]');
  await until("restocked both", async () => (await onHand()) === before + 2);
  await until("receive closed", async () => !(await page.text()).includes("Receive items"));

  await page.click("Refund return", card);
  await page.see("Confirm how much to refund for the received items.");
  assert.equal(await page.exists("Store credit"), false);
  await checkLayouts("return-refund", { desktop: true, mobile: true });
  await page.click("Refund return", 'form[aria-label="Refund return"]');
  await page.see("will be refunded as Original payment.");
  assert.equal(await page.eval(() => document.querySelector('dialog[open] .eu-button:last-child').dataset.variant), "destructive");
  await checkLayouts("return-refund-confirm", { desktop: true, mobile: true });
  await page.click("Hold refund", "dialog[open]");
  await page.click("Refund return", 'form[aria-label="Refund return"]');
  await page.click("Refund return", "dialog[open]");
  await until("return refunded", async () => {
    const current = (await api("GET", `/admin/orders/${order.id}/returns`, staff)).data[0];
    return current.status === "refunded" || current.settlement_status === "completed";
  });
  await page.goto(url);
  await page.see("refunded");

  step("customer return store credit");
  const member = await api("POST", "/store/auth/register", shopper, {
    email: "return-buyer@example.com", password: "correct-horse-battery", first_name: "Return", last_name: "Buyer",
  });
  const cart = await api("POST", "/store/carts", shopper, {});
  const buyer = { ...shopper, authorization: `Bearer ${member.access_token}`, "x-ecom-cart-token": cart.token };
  const customerPath = `/store/carts/${cart.id}`;
  await api("POST", `${customerPath}/associate`, buyer, {});
  await api("POST", `${customerPath}/items`, buyer, { variant_id: product.default_variant_id, quantity: 1 });
  const customerMethods = await api("GET", "/store/delivery_methods", buyer);
  await api("PATCH", customerPath, buyer, {
    email: "return-buyer@example.com",
    delivery_method_id: customerMethods.data.find((method) => method.fulfillment_type !== "digital").id,
    shipping_address: { first_name: "Return", last_name: "Buyer", address1: "3 Main", city: "Austin", state_code: "TX", postal_code: "78701", country_code: "US" },
  });
  const customerPay = await api("GET", `${customerPath}/payment_methods`, buyer);
  await api("POST", `${customerPath}/payments`, buyer, { payment_method_id: customerPay.data[0].id });
  const customerReady = await api("GET", customerPath, buyer);
  const customerOrder = (await api("POST", `${customerPath}/complete`, buyer, { expected_total: customerReady.total })).order;
  const customerPayment = (await api("GET", `/admin/orders/${customerOrder.id}/payments`, staff)).data[0];
  await api("POST", `/admin/orders/${customerOrder.id}/payments/${customerPayment.id}/capture`, staff, { amount: customerPayment.amount });
  const customerFulfillment = (await api("GET", `/admin/orders/${customerOrder.id}/fulfillments`, staff)).data[0];
  await api("POST", `/admin/orders/${customerOrder.id}/fulfillments/${customerFulfillment.id}/fulfill`, staff, { tracking_number: "RET2" });
  await page.goto(`${base}/orders/${customerOrder.id}`);
  await page.see("No returns on this order");
  await page.click("Create return", card);
  await page.see("Choose the shipped items and quantities coming back.");
  await page.click("Create return", 'form[aria-label="Create return"]');
  await page.see("Return created.");
  await page.click("Approve return", card);
  await page.see("Return approved.");
  await page.click("Receive items", card);
  await page.click("Receive items", 'form[aria-label="Receive items"]');
  await page.see("Return received.");
  await page.intercepting((req) => (req.method === "GET" && new URL(req.url).pathname.endsWith("/customers")
    ? { status: 500, body: { error: { code: "internal_error", message: "boom" } } }
    : null));
  await page.click("Refund return", card);
  await page.see("Could not refund this return. Reload the return to check its status before trying again.");
  await checkLayouts("return-refund-lookup-error", { desktop: true, mobile: true });
  await page.intercepting(null);
  await page.click("Close form");
  await page.click("Refund return", card);
  await page.see("Store credit");
  await page.click("Store credit", 'form[aria-label="Refund return"]');
  await page.click("Refund return", 'form[aria-label="Refund return"]');
  await page.see("will be refunded as Store credit.");
  await page.click("Refund return", "dialog[open]");
  await until("store credit refund", async () => (await api("GET", `/admin/orders/${customerOrder.id}/returns`, staff)).data[0].status === "refunded");
  await page.goto(`${base}/orders/${customerOrder.id}`);
  await page.see("refunded");
  await checkLayouts("return-refunded", { desktop: true });

  await as(["read_orders", "read_fulfillments"]);
  await page.goto(url);
  await page.see("Returns");
  assert.equal((await page.text()).includes("Create return"), false);
  await page.rewriting(null);
}

async function csvImportExport({ store, base }) {
  const staff = await staffHeaders(store);
  const imports = `${base}/settings/imports`;
  const productsCsv = join(kernel.dir, "products.csv");
  const customersCsv = join(kernel.dir, "customers.csv");
  const badCsv = join(kernel.dir, "notes.txt");
  writeFileSync(productsCsv, "slug,sku,name,price\ncsv-mug,CSV-MUG,Csv Mug,9.00\n");
  writeFileSync(
    customersCsv,
    "email,first_name,last_name\ncsv-ann@example.com,Ann,Lee\nnot-an-email,Bad,Row\n",
  );
  writeFileSync(badCsv, "not a csv");

  step("csv import and export");
  await page.goto(`${base}/products`);
  await page.see("Import CSV");
  await page.see("Export CSV");
  await checkLayouts("product-csv-actions", { desktop: true, mobile: true });
  await page.click("Import CSV");
  await until("import form", async () => (await page.path()).includes("import=new"));
  await page.see("Choose what to import and select a CSV file up to 100 MB.");
  await page.click("Upload CSV");
  await page.see("Choose a CSV file to upload.");
  await page.upload("#import-file", badCsv);
  await page.click("Upload CSV");
  await page.see("Choose a .csv file.");
  assert.equal(
    (await page.text()).includes("Could not upload this CSV. Check that the file is UTF-8 with one header row and try again."),
    false,
  );
  await page.upload("#import-file", productsCsv);
  await page.click("Download template");
  await page.click("Upload CSV");
  await page.see("Column mapping");
  await page.see("Match each field with a column from your file. Required fields must be mapped.");
  await checkLayouts("csv-mapping", { desktop: true, mobile: true });
  await page.click("Start import");
  await until("product import finished", async () => (await page.text()).includes("Completed"), 30000);
  const imported = (await api("GET", "/admin/products?filter[search][contains]=CSV-MUG", staff)).data;
  assert.equal(imported[0]?.name, "Csv Mug");

  await page.goto(`${base}/customers`);
  await page.click("Import CSV");
  await page.upload("#import-file", customersCsv);
  await page.click("Upload CSV");
  await page.see("Column mapping");
  await page.click("Start import");
  await until("customer import finished", async () => (await page.text()).includes("Completed"), 30000);
  await page.see("Retry failed rows");
  await page.click("Failed");
  await page.see("Failed");
  await page.see("email is invalid");
  await checkLayouts("csv-failed-rows", { desktop: true });

  await page.goto(`${base}/products`);
  await page.click("Export CSV");
  await until("product export ready", async () => (await page.text()).includes("Download CSV"), 30000);
  await page.click("Download CSV");

  const held = await api("POST", "/admin/exports", staff, { kind: "products", filters: [] });
  let holdPending = true;
  await page.rewriting((req, body) => {
    if (!holdPending || req.method !== "GET") return null;
    if (!new URL(req.url).pathname.endsWith(`/exports/${held.id}`)) return null;
    return { ...body, status: "pending" };
  });
  await page.goto(`${imports}?export=${encodeURIComponent(held.id)}`);
  await page.see("Preparing export");
  await checkLayouts("csv-export-held", { desktop: true, mobile: true });
  page.requests.length = 0;
  const watchUntil = Date.now() + 20000;
  await until("held export still preparing", async () => Date.now() >= watchUntil, 25000);
  const heldText = await page.text();
  assert.equal(
    heldText.includes("This export is still running. Come back to Imports and exports to download it."),
    false,
  );
  assert.equal(heldText.includes("Preparing export"), true);
  const polls = page.requests.filter(
    (request) => request.method === "GET" && new URL(request.url).pathname.endsWith(`/exports/${held.id}`),
  ).length;
  assert.ok(polls >= 7 && polls <= 14, `held export sent ${polls} polls in 20 seconds`);
  holdPending = false;
  await until("held export ready", async () => (await page.text()).includes("Download CSV"), 10000);
  await checkLayouts("csv-export-held-ready", { desktop: true });
  await page.rewriting(null);

  await page.goto(imports);
  await page.see("Imports and exports");
  await page.see("IMP1");
  await page.see("EXP1");
  await checkLayouts("csv-imports", { desktop: true, mobile: true });

  await loadFails("/imports", imports, "Could not load imports. Retry, or sign in again if your session expired.");
  await page.goto(imports);
  await page.see("IMP1");

  await as(["read_products"]);
  await page.goto(`${base}/products`);
  await page.see("Export CSV");
  assert.equal((await page.text()).includes("Import CSV"), false);
  await as(["write_products"]);
  await page.goto(imports);
  await page.see("Import CSV");
  await page.settled();
  await page.rewriting(null);
}

async function b2b({ store, base }) {
  step("b2b");
  const staff = await staffHeaders(store);
  const products = (await api("GET", "/admin/products", staff)).data;
  const product = products.find((row) => row.name === "Stoneware Mug") || products[0];
  assert.ok(product, "product for catalog");
  const customers = (await api("GET", "/admin/customers", staff)).data;
  const customer = customers[0];
  assert.ok(customer, "customer for company");

  await api("POST", "/admin/customers", staff, { email: "beyond@example.com" });
  const firstCustomers = await api("GET", "/admin/customers?limit=25", staff);
  const laterCustomers = [];
  let customerCursor = firstCustomers.meta?.next_cursor;
  while (customerCursor) {
    const next = await api("GET", `/admin/customers?limit=25&cursor=${encodeURIComponent(customerCursor)}`, staff);
    laterCustomers.push(...next.data);
    customerCursor = next.meta?.next_cursor;
  }
  const later = laterCustomers[0];
  assert.ok(later, "customer past the first page");
  assert.equal(firstCustomers.data.some((row) => row.id === later.id), false);

  await page.click("Customer groups", "nav");
  await page.see("No customer groups yet");
  await checkLayouts("customer-groups-empty", { desktop: true, mobile: true });
  await page.click("Create customer group");
  await page.fill("Group name", "Wholesale");
  await page.click("Create customer group", "form");
  await page.see("Wholesale");
  await page.choose("#group-customer", later.email);
  await page.click("Add customer");
  await page.see(later.id);

  await page.click("Companies", "nav");
  await page.see("No companies yet");
  await checkLayouts("companies-empty", { desktop: true, mobile: true });
  await page.click("Create company");
  await page.fill("Company name", "Acme");
  await page.click("Require a PO number");
  await page.click("Create company", "form");
  await page.see("Acme");
  await page.goto(`${base}/companies`);
  await page.see("Required");
  await page.click("Acme");
  await page.choose("#company-customer", later.email);
  await page.choose("#company-role", "Buyer");
  await page.click("Add member");
  await page.see(later.email);
  await page.see("buyer");
  await page.fill("Tax kind", "eu_vat");
  await page.fill("Tax value", "DE123");
  await page.click("Add tax identifier");
  await page.see("DE123");
  await page.fill("Certificate number", "RS-1");
  await page.click("Add exemption certificate");
  await page.see("RS-1");

  await page.goto(`${base}/companies?new`);
  await page.fill("Company name", "West");
  await page.choose("#company-parent", "Acme");
  await page.click("Create company", "form");
  await page.see("West");
  await page.see("division");
  const tree = (await api("GET", "/admin/companies", staff)).data;
  const acmeRoot = tree.find((row) => row.name === "Acme");
  const west = tree.find((row) => row.name === "West");
  await page.goto(`${base}/companies/${acmeRoot.id}`);
  await page.see("West");
  await page.click("West");
  await until("company tree", async () => (await page.path()) === `/admin/${store}/companies/${west.id}`);
  assert.equal((await page.text()).includes("This page does not exist."), false);
  await page.see("division");

  await page.click("Catalogs", "nav");
  await page.see("No catalogs yet");
  await checkLayouts("catalogs-empty", { desktop: true, mobile: true });
  await page.click("Create catalog");
  await page.fill("Catalog name", "Trade");
  await page.click("Create catalog", "form");
  await page.see("Open price list");
  const catalogRow = (await api("GET", "/admin/catalogs", staff)).data.find((row) => row.name === "Trade");
  const catalog = await api("GET", `/admin/catalogs/${catalogRow.id}`, staff);
  await page.click("Open price list");
  await until("owned price list", async () => (await page.path()) === `/admin/${store}/products/price-lists/${catalog.price_list_id}`);
  assert.equal((await page.text()).includes("This page does not exist."), false);
  await page.see("Open catalog");
  await page.click("Open catalog");
  await until("owned catalog", async () => (await page.path()) === `/admin/${store}/products/catalogs/${catalog.id}`);
  assert.equal((await page.text()).includes("This page does not exist."), false);
  await page.see("Open price list");
  await page.choose("#catalog-product", "Stoneware Mug");
  await page.click("Add product");
  await page.see("Stoneware Mug");
  const currency = (await api("GET", "/admin/dashboard_context", staff)).default_currency;
  const shown = await api("GET", `/admin/catalogs/${catalog.id}/products?currency=${encodeURIComponent(currency)}`, staff);
  const variant = shown.data[0].variants[0].variant_id;
  const catalogPrice = shown.data[0].variants[0].price?.amount;
  assert.ok(catalogPrice, "catalog price in the store currency");
  await page.see(catalogPrice);
  await page.choose("#catalog-rule-variant", "Stoneware Mug");
  await page.fill("Rule minimum quantity", "6");
  await page.click("Save quantity rule");
  await page.see("Quantity rule saved.");
  const companies = (await api("GET", "/admin/companies", staff)).data;
  const acme = companies.find((row) => row.name === "Acme");
  await page.choose("#catalog-audience-kind", "Company");
  await page.choose("#catalog-audience-id", "Acme");
  await page.click("Assign catalog");
  await page.see(acme.id);
  await page.gone("Assign catalog");
  assert.equal(await page.exists("#catalog-audience-kind"), false);
  await page.click("Activate catalog");
  await page.see("active");

  await page.click("Price lists", "nav");
  await page.see("Trade");
  const ownedRow = await page.eval(() => [...document.querySelectorAll("main table tbody tr")].map((tr) => [...tr.querySelectorAll("td")].map((td) => td.innerText.trim())).find((cells) => cells[0] === "Trade"));
  assert.deepEqual(ownedRow?.slice(2), ["Trade"]);
  assert.equal(ownedRow?.[2] === catalog.id, false);
  await checkLayouts("price-lists", { desktop: true, mobile: true });
  await page.click("Trade");
  await page.see("Open catalog");
  await page.click("Open catalog");
  await until("catalog from list", async () => (await page.path()) === `/admin/${store}/products/catalogs/${catalog.id}`);
  await page.click("Open price list");
  await until("price list again", async () => (await page.path()) === `/admin/${store}/products/price-lists/${catalog.price_list_id}`);
  await page.choose("#price-list-product", "Stoneware Mug");
  await page.click("Add product to price list");
  await until("price list variant", async () => (await page.text()).includes(variant));
  await page.choose("#price-list-variant", variant);
  await page.fill("#price-list-qty", "1");
  await page.fill("#price-list-amount", "9.00");
  await page.click("Save quantity break");
  await page.see("9.00");
  await page.fill("#price-list-qty", "10");
  await page.fill("#price-list-amount", "7.00");
  await page.click("Save quantity break");
  await page.see("7.00");
  if ((await page.text()).includes("Activate price list")) {
    await page.click("Activate price list");
  }
  await page.see("Status: active");
  await checkLayouts("price-list-detail", { desktop: true, mobile: true });

  await page.goto(`${base}/products/price-lists?new`);
  await page.fill("Price list name", "Standalone");
  await page.click("Create price list", "form");
  await page.see("Standalone");
  await page.choose("#price-list-product", "Stoneware Mug");
  await page.click("Add product to price list");
  await page.choose("#price-list-variant", variant);
  await page.fill("#price-list-qty", "5");
  await page.fill("#price-list-amount", "8.00");
  await page.click("Save quantity break");
  await page.see("8.00");
  await page.click("Activate price list");
  await page.see("Status: active");
  await page.click("Price lists", "nav");
  const standaloneRow = await page.eval(() => [...document.querySelectorAll("main table tbody tr")].map((tr) => [...tr.querySelectorAll("td")].map((td) => td.innerText.trim())).find((cells) => cells[0] === "Standalone"));
  assert.deepEqual(standaloneRow?.slice(2), ["Standalone"]);
}

async function eurListPrice() {
  step("eur list price");
  const eur = await startKernel(bin, dist);
  const call = async (method, path, headers, body) => {
    const res = await fetch(`${eur.origin}/api/v1${path}`, {
      method,
      headers: { "content-type": "application/json", "idempotency-key": randomUUID(), ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const out = await res.json().catch(() => null);
    assert.ok(res.ok, `${method} ${path}: ${res.status} ${JSON.stringify(out?.error)}`);
    return out;
  };
  try {
    await page.goto(eur.setupUrl);
    await page.see("Set up this store");
    await page.fill("First name", "Ada");
    await page.fill("Last name", "Owner");
    await page.fill("Email", email);
    await page.fill("Password", password);
    await page.fill("Confirm password", password);
    await page.fill("Store name", "Rhein Goods");
    await page.choose("#country_code", "Germany");
    await page.see("Store currency: EUR");
    await page.click("Create store");
    await page.see("No products yet");
    const store = (await page.path()).split("/")[2];
    const base = `${eur.origin}/admin/${store}`;
    await page.click("Create product", "main");
    await until("editor", () => page.exists("#name"));
    await page.fill("#name", "Berlin Mug");
    await page.fill("#slug", "berlin-mug");
    await page.fill("#sku-0", "BER-01");
    await page.fill("#price-0", "12.00");
    await page.fill("#stock-0", "4");
    await page.click("Save product");
    await until("eur product", async () => /products\/[0-9a-f-]{36}$/.test(await page.path()));
    await page.see("Base price (EUR)");
    await page.see("BER-01");

    const session = await call("POST", "/admin/auth/login", {}, { email, password });
    const staff = { authorization: `Bearer ${session.access_token}`, "x-ecom-store-id": store };
    assert.equal((await call("GET", "/admin/dashboard_context", staff)).default_currency, "EUR");

    await page.goto(`${base}/products/catalogs?new`);
    await page.fill("Catalog name", "Trade");
    await page.click("Create catalog", "form");
    await page.see("Open price list");
    const catalogRow = (await call("GET", "/admin/catalogs", staff)).data.find((row) => row.name === "Trade");
    const catalog = await call("GET", `/admin/catalogs/${catalogRow.id}`, staff);
    await page.click("Open price list");
    await until("eur price list", async () => (await page.path()) === `/admin/${store}/products/price-lists/${catalog.price_list_id}`);
    await page.click("Open catalog");
    await until("eur catalog", async () => (await page.path()) === `/admin/${store}/products/catalogs/${catalog.id}`);
    await page.choose("#catalog-product", "Berlin Mug");
    await page.click("Add product");
    await page.see("Berlin Mug");
    await page.see("12.00");
    const shown = await call("GET", `/admin/catalogs/${catalog.id}/products?currency=EUR`, staff);
    assert.equal(shown.data[0].variants[0].price.amount, "12.00");
    assert.equal(shown.data[0].variants[0].price.currency, "EUR");
    const variant = shown.data[0].variants[0].variant_id;
    await checkLayouts("eur-catalog", { desktop: true, mobile: true });

    await page.click("Open price list");
    await page.see("Open catalog");
    await page.choose("#price-list-product", "Berlin Mug");
    await page.click("Add product to price list");
    await until("eur variant", async () => (await page.text()).includes(variant));
    await page.choose("#price-list-variant", variant);
    await page.fill("#price-list-qty", "1");
    await page.fill("#price-list-amount", "9.00");
    await page.click("Save quantity break");
    await page.see("9.00");
    assert.equal((await page.text()).includes("currency must match the store currency"), false);
    const listed = await call("GET", `/admin/price_lists/${catalog.price_list_id}/products`, staff);
    assert.equal(listed.data.some((row) => row.amount === "9.00"), true);
    await checkLayouts("eur-price-list", { desktop: true, mobile: true });
  } finally {
    await eur.close();
  }
}

async function pluginsFlow({ store, base }) {
  step("plugins");
  kernel.cli("plugin", "install", deskArchive);
  await until("plugin install visible", async () => {
    const listed = await api("GET", "/admin/store_plugins", await staffHeaders(store));
    return listed.data?.some((row) => row.plugin === "acme.desk");
  }, 20000);

  await page.goto(`${base}/settings`);
  await page.see("Plugins");
  await page.click("Plugins");
  await page.see("Acme desk");
  await page.see("acme.desk");
  const listText = await page.text();
  for (const banned of ["Install plugin", "Rollback", "Uninstall", "Purge"]) {
    assert.equal(listText.includes(banned), false, banned);
  }
  await checkLayouts("plugins-list", { desktop: true, mobile: true });

  await page.click("Acme desk");
  await page.see("Grant this capability");
  await page.see("Deny this capability");
  const radios = await page.eval(() =>
    [...document.querySelectorAll('input[type=radio]')].map((el) => el.checked),
  );
  assert.ok(radios.length >= 2 && radios.every((checked) => !checked));
  const grants = await page.eval(() =>
    [...document.querySelectorAll('input[type=radio][value=granted]')].length,
  );
  for (let i = 0; i < grants; i++) {
    await page.eval((index) => {
      const el = document.querySelectorAll('input[type=radio][value=granted]')[index];
      el.click();
    }, i);
  }
  await page.click("Save capability decisions");
  await page.see("Capability decisions saved.");
  await page.see("Enable plugin");
  await page.click("Enable plugin");
  await page.see("Plugin enabled.");
  await checkLayouts("plugin-detail", { desktop: true, mobile: true });

  const staffNav = await staffHeaders(store);
  const liveUi = await api("GET", "/admin/plugin_ui?locale=en", staffNav);
  const parented = [];
  for (const plugin of liveUi.plugins || []) {
    for (const entry of plugin.contributions?.navigation || []) {
      if (!entry.parent) continue;
      const pageId = entry.page || entry.id || "";
      parented.push({
        parent: entry.parent,
        label: String(entry.label || "").replace(/^@/, ""),
        path: `x/${plugin.plugin}/${pageId}`,
      });
    }
  }
  await page.rewriting((req, body) => {
    if (!req.url.includes("/plugin_ui")) return null;
    const plugins = body.plugins || [];
    const desk = plugins.find((plugin) => plugin.plugin === "acme.desk");
    if (!desk) return null;
    desk.contributions = desk.contributions || {};
    const navigation = [...(desk.contributions.navigation || [])];
    if (!navigation.some((entry) => entry.parent === "products")) {
      navigation.push({
        id: "desk.nav",
        label: "Desk nav",
        page: "desk.nav",
        parent: "products",
      });
    }
    if (!navigation.some((entry) => entry.parent === "categories")) {
      navigation.push({
        id: "desk.cat",
        label: "Desk category",
        page: "desk.cat",
        parent: "categories",
      });
    }
    desk.contributions.navigation = navigation;
    return body;
  });
  await page.goto(`${base}/products`);
  await until("parented plugin nav", async () => {
    const links = await page.eval(() =>
      [...document.querySelectorAll("nav a")].map((a) => ({
        label: a.innerText.trim(),
        href: a.getAttribute("href") || "",
      })),
    );
    const products = links.some(
      (link) => link.label === "Desk nav" && link.href.includes("/x/acme.desk/desk.nav"),
    );
    const categories = links.some(
      (link) => link.label === "Desk category" && link.href.includes("/x/acme.desk/desk.cat"),
    );
    const live = parented.every((row) =>
      links.some((link) => link.label === row.label && link.href.includes(`/${row.path}`)),
    );
    return products && categories && live;
  });
  await page.rewriting(null);

  await page.goto(`${base}/settings`);
  await page.see("Desk");
  await checkLayouts("plugins-settings", { desktop: true, mobile: true });

  const staffForPanel = await staffHeaders(store);
  const products = await api("GET", "/admin/products?limit=1", staffForPanel);
  assert.ok(products.data?.[0]?.id, "a product for the plugin panel");
  await page.goto(`${base}/products/${products.data[0].id}`);
  await page.see("Desk");
  const panelText = await page.text();
  assert.equal(panelText.includes('{"plugin":"acme.desk"'), false, "plugin panel dumped JSON");
  await checkLayouts("plugin-panel", { desktop: true, mobile: true });

  const staff = await staffHeaders(store);
  const ui = await api("GET", "/admin/plugin_ui?locale=en", staff);
  const desk = ui.plugins.find((plugin) => plugin.plugin === "acme.desk");
  assert.ok(desk?.screens?.[0]?.url, "screen url");
  await page.goto(`${base}/x/acme.desk/desk`);
  await until("plugin frame", () => page.exists("iframe"));
  const frame = await page.eval(() => {
    const iframe = document.querySelector("iframe");
    return {
      title: iframe?.title,
      sandbox: iframe?.getAttribute("sandbox"),
      referrer: iframe?.getAttribute("referrerpolicy"),
      allow: iframe?.getAttribute("allow"),
      src: iframe?.src,
      height: iframe?.getBoundingClientRect().height,
    };
  });
  assert.equal(frame.sandbox, "allow-scripts allow-same-origin allow-forms");
  assert.equal(frame.referrer, "no-referrer");
  assert.equal(frame.allow, "");
  assert.ok(frame.src.startsWith(new URL(desk.screens[0].url).origin));
  assert.ok(frame.height >= 320, `loading height ${frame.height}`);
  await page.eval(() => {
    window.postMessage({ ecom: "ui", type: "resize", height: 9000, marker: "foreign-origin" }, "*");
  });
  await page.eval((origin) => {
    const iframe = document.querySelector("iframe");
    window.dispatchEvent(new MessageEvent("message", {
      data: JSON.stringify({ ecom: "ui", type: "resize", height: 12000 }),
      origin,
      source: iframe.contentWindow,
    }));
  }, new URL(desk.screens[0].url).origin);
  await until("resize clamp", async () => {
    const height = await page.eval(() => document.querySelector("iframe")?.getBoundingClientRect().height);
    return height === 10000;
  });
  await new Promise((resolve) => setTimeout(resolve, 12000));
  const afterTimeout = await page.eval(() => ({
    iframe: Boolean(document.querySelector("iframe")),
    text: document.body.innerText,
  }));
  assert.equal(
    afterTimeout.text.includes("This plugin screen did not start."),
    false,
    "desk iframe was replaced by the timeout copy",
  );
  assert.equal(afterTimeout.iframe, true, "desk iframe disappeared after the handshake window");
  await page.eval(() => {
    const iframe = document.querySelector("iframe");
    iframe.src = iframe.src;
  });
  await page.see("This plugin screen reloaded and lost its connection. Retry plugin screen.");
  await checkLayouts("plugin-screen", { desktop: true, mobile: true });

  await as(["read_plugins"]);
  const stripe = (await api("GET", "/admin/store_plugins", staff)).data.find((row) =>
    (row.name || "").toLowerCase().includes("stripe") || row.plugin.includes("stripe"),
  );
  if (stripe) {
    await page.goto(`${base}/settings/plugins/${stripe.plugin}`);
    await page.see("********").catch(async () => page.see("No secret is stored yet."));
    assert.equal((await page.text()).includes("Save plugin settings"), false);
    assert.equal((await page.text()).includes("Enable plugin"), false);
  } else {
    await page.goto(`${base}/settings/plugins/acme.desk`);
    await page.see("Acme desk");
    assert.equal((await page.text()).includes("Save capability decisions"), false);
  }
  await page.rewriting(null);
  await page.goto(`${base}/settings/plugins`);
  await page.see("Plugins");
}

