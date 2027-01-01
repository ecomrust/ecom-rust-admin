// Starts a private ecom kernel and a headless Chrome driven over the DevTools protocol.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, existsSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

export async function until(what, check, ms = 15000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      last = await check();
      if (last) return last;
    } catch (err) {
      last = err;
    }
    await sleep(50);
  }
  throw new Error(`timed out waiting for ${what}${last instanceof Error ? `: ${last.message}` : ""}`);
}

function freePort() {
  return new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });
}

async function stop(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const gone = new Promise((done) => child.once("exit", done));
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), 5000);
  await gone;
  clearTimeout(timer);
}

// Starts the local Stripe mock that sits beside the kernel binary, when there is one.
async function startStripeMock(bin) {
  const mockBin = process.env.STRIPE_MOCK_BIN || join(dirname(resolve(bin)), "stripe-mock");
  if (!existsSync(mockBin)) return null;
  const child = spawn(resolve(mockBin), [], {
    env: { ...process.env, STRIPE_MOCK_ADDR: "127.0.0.1:0", STRIPE_MOCK_SECRET_KEY: "", STRIPE_MOCK_WEBHOOK_SECRET: "", STRIPE_MOCK_WEBHOOK_URL: "" },
  });
  let log = "";
  child.stdout.on("data", (chunk) => (log += chunk));
  try {
    const origin = await until("Stripe mock", () => {
      if (child.exitCode !== null) throw new Error(`stripe-mock exited: ${log}`);
      return log.match(/listening on (\S+)/)?.[1];
    });
    return { origin, close: () => stop(child) };
  } catch (err) {
    await stop(child);
    throw err;
  }
}

export async function startKernel(bin, adminDir) {
  if (!bin || !existsSync(bin)) {
    throw new Error(bin ? `ECOM_BIN is missing: ${bin}` : "ECOM_BIN is unset");
  }
  const stripe = await startStripeMock(bin);
  const dir = mkdtempSync(join(tmpdir(), "ecom-admin-e2e-"));
  const port = await freePort();
  const url = `sqlite://${dir}/ecom.sqlite?mode=rwc`;
  const origin = `http://localhost:${port}`;
  const env = {
    ...process.env,
    ECOM_MODE: "development",
    ECOM_DATABASE__URL: url,
    ECOM_DATABASE__MIGRATION_URL: url,
    ECOM_SERVER__BIND: `127.0.0.1:${port}`,
    ECOM_SERVER__PUBLIC_URL: origin,
    ECOM_PORTALS__ADMIN_DIR: resolve(adminDir),
    ECOM_FILES_ROOT: join(dir, "files"),
    // Stripe traffic never leaves this machine, even without the mock.
    ECOM_PLUGINS__DEV_HTTP_OVERRIDES: `api.stripe.com=${stripe?.origin ?? "http://127.0.0.1:9"}`,
    // Webhooks go to the test's own receiver on this machine.
    ECOM_WEBHOOKS__ALLOWED_INTERNAL_HOSTS: "127.0.0.1",
    ECOM_PLUGINS__ALLOW_UNSIGNED: "false",
    ECOM_PORTALS__SANDBOX_ORIGIN: `http://sandbox.localhost:${port}`,
    ECOM_PLUGINS__CACHE_DIR: join(dir, "plugin-cache"),
  };
  const deskKey = "/agent/repos/ecom-rust/plugins/acme.desk/keys/acme-2026-01.pub";
  if (existsSync(deskKey)) {
    env.ECOM_PLUGINS__TRUSTED_KEYS = `acme:acme-2026-01:${readFileSync(deskKey).toString("base64")}`;
  }
  const cli = (...args) => {
    const run = spawnSync(resolve(bin), args, { cwd: dir, env, encoding: "utf8" });
    if (run.status !== 0) throw new Error(`ecom ${args[0]} failed: ${run.stderr}`);
    return run.stdout.trim();
  };
  try {
    cli("migrate");
  } catch (err) {
    await stripe?.close();
    throw err;
  }
  const server = spawn(resolve(bin), ["server"], { cwd: dir, env });
  let log = "";
  server.stdout.on("data", (chunk) => (log += chunk));
  server.stderr.on("data", (chunk) => (log += chunk));
  const close = async () => {
    await stop(server);
    await stripe?.close();
    rmSync(dir, { recursive: true, force: true });
  };
  try {
    const setupUrl = await until("kernel setup URL", () => {
      if (server.exitCode !== null) throw new Error(`kernel exited: ${log}`);
      return log.match(/Setup URL: (\S+)/)?.[1];
    }, 120000);
    await until("kernel health", async () => (await fetch(`${origin}/health/live`)).ok);
    return { dir, origin, setupUrl, cli, close, stripe: stripe?.origin };
  } catch (err) {
    await close();
    throw err;
  }
}

export async function startBrowser() {
  const profile = mkdtempSync(join(tmpdir(), "ecom-admin-chrome-"));
  const chrome = spawn(process.env.CHROME_BIN || "google-chrome", [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--disable-gpu",
    "--window-size=1280,900",
    ...(process.env.CHROME_ARGS ? process.env.CHROME_ARGS.split(" ") : []),
    "about:blank",
  ]);
  let stderr = "";
  chrome.stderr.on("data", (chunk) => (stderr += chunk));
  const close = async () => {
    await stop(chrome);
    // Chrome helpers can still be writing briefly after the main process exits.
    for (let i = 0; i < 20; i++) {
      try {
        rmSync(profile, { recursive: true, force: true });
        return;
      } catch {
        await sleep(200);
      }
    }
  };
  try {
    const portFile = join(profile, "DevToolsActivePort");
    const port = await until("Chrome", () => {
      if (chrome.exitCode !== null) throw new Error(`Chrome exited: ${stderr}`);
      return existsSync(portFile) && readFileSync(portFile, "utf8").split("\n")[0];
    });
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    const page = new Page(new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl));
    await page.ready;
    await page.send("Page.enable");
    await page.send("Runtime.enable");
    await page.send("Log.enable");
    await page.send("Network.enable");
    await page.viewport(1280, 900);
    return { page, close };
  } catch (err) {
    await close();
    throw err;
  }
}

class Page {
  constructor(socket) {
    this.socket = socket;
    this.next = 0;
    this.pending = new Map();
    this.problems = [];
    this.requests = [];
    this.pluginUiPending = new Set();
    this.pluginUiDone = 0;
    this.intercept = null;
    this.ready = new Promise((done) => socket.addEventListener("open", done));
    socket.addEventListener("message", ({ data }) => {
      const message = JSON.parse(data);
      if (message.id) {
        const { done, fail } = this.pending.get(message.id);
        this.pending.delete(message.id);
        message.error ? fail(new Error(message.error.message)) : done(message.result);
      } else {
        this.event(message.method, message.params);
      }
    });
  }

  event(method, params) {
    if (method === "Runtime.exceptionThrown") {
      this.problems.push(params.exceptionDetails.exception?.description || params.exceptionDetails.text);
    }
    if (method === "Runtime.consoleAPICalled" && params.type === "error") {
      this.problems.push(params.args.map((arg) => arg.value ?? arg.description).join(" "));
    }
    if (method === "Log.entryAdded" && /Content Security Policy/i.test(params.entry.text)) {
      this.problems.push(params.entry.text);
    }
    if (method === "Network.requestWillBeSent" && params.request.url.includes("/api/")) {
      this.requests.push({ method: params.request.method, url: params.request.url });
      if (params.request.url.includes("/plugin_ui")) this.pluginUiPending.add(params.requestId);
    }
    if (method === "Network.loadingFinished" && this.pluginUiPending.delete(params.requestId)) {
      this.pluginUiDone += 1;
    }
    if (method === "Fetch.requestPaused" && params.responseStatusCode !== undefined) {
      const rewriter = this.rewriter;
      this.rewrite(params).catch((err) => {
        // Turning interception off releases requests that were still paused.
        if (rewriter !== this.rewriter && /Invalid InterceptionId|Fetch domain is not enabled/i.test(err.message)) return;
        this.problems.push(`rewrite failed: ${err.message}`);
        this.send("Fetch.continueRequest", { requestId: params.requestId }).catch(() => {});
      });
      return;
    }
    if (method === "Fetch.requestPaused") {
      const reply = this.intercept?.(params.request);
      if (reply) {
        this.send("Fetch.fulfillRequest", {
          requestId: params.requestId,
          responseCode: reply.status,
          responseHeaders: [{ name: "Content-Type", value: "application/json" }],
          body: Buffer.from(JSON.stringify(reply.body)).toString("base64"),
        }).catch(() => {});
      } else {
        this.send("Fetch.continueRequest", { requestId: params.requestId }).catch(() => {});
      }
    }
  }

  send(method, params = {}) {
    const id = ++this.next;
    return new Promise((done, fail) => {
      this.pending.set(id, { done, fail });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async rewrite(params) {
    // Interception may be turned off while this response is being read.
    const rewriter = this.rewriter;
    if (this.dropping?.(params.request)) {
      return this.send("Fetch.failRequest", { requestId: params.requestId, errorReason: "ConnectionReset" });
    }
    if (!rewriter) return this.send("Fetch.continueRequest", { requestId: params.requestId });
    const { body, base64Encoded } = await this.send("Fetch.getResponseBody", { requestId: params.requestId });
    const text = base64Encoded ? Buffer.from(body, "base64").toString() : body;
    const next = text ? await rewriter(params.request, JSON.parse(text)) : null;
    if (!next) return this.send("Fetch.continueRequest", { requestId: params.requestId });
    await this.send("Fetch.fulfillRequest", {
      requestId: params.requestId,
      responseCode: params.responseStatusCode,
      responseHeaders: params.responseHeaders.filter((h) => !/^content-(length|encoding)$/i.test(h.name)),
      body: Buffer.from(JSON.stringify(next)).toString("base64"),
    });
  }

  // Changes live API responses, for states the kernel cannot produce on demand.
  async rewriting(handler, pattern = "*/api/v1/admin/*") {
    this.rewriter = handler;
    if (handler) await this.send("Fetch.enable", { patterns: [{ urlPattern: pattern, requestStage: "Response" }] });
    else await this.send("Fetch.disable");
  }

  // Lets matching requests reach the kernel and loses their responses.
  async losing(match) {
    this.dropping = match;
    await this.rewriting(match ? () => null : null);
  }

  async intercepting(handler) {
    this.intercept = handler;
    if (handler) await this.send("Fetch.enable", { patterns: [{ urlPattern: "*/api/*" }] });
    else await this.send("Fetch.disable");
  }

  viewport(width, height) {
    this.width = width;
    return this.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 768 });
  }

  async eval(fn, ...args) {
    const expression = `(${fn})(...${JSON.stringify(args)})`;
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
      userGesture: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
    return result.value;
  }

  async waitPluginUi(doneBefore) {
    const path = await this.eval(() => location.pathname);
    if (!/\/admin\/[0-9a-f-]{36}(\/|$)/.test(path)) return;
    await until("plugin_ui", () => this.pluginUiDone > doneBefore);
    // The shell rebuilds once when that first plugin_ui answer arrives.
    await sleep(50);
    await until("plugin ui shell", async () => !(await this.exists('[role="status"][aria-busy="true"]')));
  }

  async goto(url) {
    const doneBefore = this.pluginUiDone;
    await this.send("Page.navigate", { url });
    await this.settled();
    await this.waitPluginUi(doneBefore);
  }

  async reload() {
    const doneBefore = this.pluginUiDone;
    await this.eval(() => (window.stale = true));
    await this.send("Page.reload");
    await until("reload", () => this.eval(() => !window.stale && document.readyState === "complete"));
    await this.waitPluginUi(doneBefore);
  }

  async settled() {
    await sleep(100);
    await until("page load", () => this.eval(() => document.readyState === "complete"));
  }

  path() {
    return this.eval(() => location.pathname + location.search);
  }

  text() {
    return this.eval(() => document.body.innerText);
  }

  async see(text) {
    try {
      await until(`"${text}"`, async () => (await this.text()).includes(text));
    } catch (err) {
      throw new Error(`${err.message}; page shows:\n${await this.text()}`);
    }
  }

  async gone(text) {
    await until(`"${text}" to go`, async () => !(await this.text()).includes(text));
  }

  // Finds a visible control by its accessible text and clicks its centre with the mouse.
  async click(label, scope = "body") {
    const point = await until(`clickable "${label}" in ${scope}`, () =>
      this.eval((label, scope) => {
        const root = document.querySelector(scope);
        if (!root) return null;
        const name = (el) => (el.getAttribute("aria-label") || el.innerText || "").trim();
        const el = [...root.querySelectorAll("a, button, summary, label, input[type=checkbox]")].find(
          (el) => name(el) === label && !el.matches(":disabled") && el.getClientRects().length,
        );
        if (!el) return null;
        el.scrollIntoView({ block: "center" });
        const box = el.getBoundingClientRect();
        return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
      }, label, scope),
    ).catch(async (err) => {
      throw new Error(`${err.message}; page shows:\n${await this.text()}`);
    });
    for (const type of ["mousePressed", "mouseReleased"]) {
      await this.send("Input.dispatchMouseEvent", { type, ...point, button: "left", clickCount: 1 });
    }
    await sleep(50);
  }

  async fill(selector, value) {
    await until(selector, () =>
      this.eval((selector) => {
        const el = selector.startsWith("#") || selector.includes("[")
          ? document.querySelector(selector)
          : [...document.querySelectorAll("label")].find((l) => l.innerText.trim() === selector)?.control;
        if (!el) return false;
        el.focus();
        el.select();
        return true;
      }, selector),
    );
    await this.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    if (value) await this.send("Input.insertText", { text: value });
  }

  async choose(selector, label) {
    await until(`${selector} = ${label}`, () =>
      this.eval((selector, label) => {
        const el = document.querySelector(selector);
        const option = el && [...el.options].find((o) => o.text === label);
        if (!option) return false;
        el.value = option.value;
        el.dispatchEvent(new Event("change", { bubbles: true }));
        return true;
      }, selector, label),
    );
  }

  value(selector) {
    return this.eval((selector) => document.querySelector(selector)?.value, selector);
  }

  exists(selector) {
    return this.eval((selector) => Boolean(document.querySelector(selector)), selector);
  }

  disabled(label) {
    return this.eval(
      (label) => [...document.querySelectorAll("button")].find((b) => b.innerText.trim() === label && b.getClientRects().length)?.disabled,
      label,
    );
  }

  async upload(selector, file) {
    const { root } = await this.send("DOM.getDocument");
    const { nodeId } = await this.send("DOM.querySelector", { nodeId: root.nodeId, selector });
    await this.send("DOM.setFileInputFiles", { nodeId, files: [file] });
  }

  async key(key) {
    const codes = { Enter: 13, Escape: 27, Tab: 9 };
    const base = { key, code: key, windowsVirtualKeyCode: codes[key] };
    await this.send("Input.dispatchKeyEvent", { type: "keyDown", ...base, text: key === "Enter" ? "\r" : undefined });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
  }

  async fits() {
    // Mobile browsers widen innerWidth with overflowing content, so compare to the requested width.
    const overflow = (await this.eval(() => document.documentElement.scrollWidth)) - this.width;
    if (overflow > 0) throw new Error(`${await this.path()} overflows the viewport by ${overflow}px`);
  }

  async shot(dir, name) {
    if (!dir) return;
    mkdirSync(dir, { recursive: true });
    await this.eval(() => {
      window.scrollTo(0, 0);
      document.activeElement?.blur();
    });
    await sleep(150);
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(dir, `admin-${name}.png`), Buffer.from(data, "base64"));
  }
}
