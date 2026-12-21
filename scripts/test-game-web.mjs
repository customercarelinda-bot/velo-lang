// npm install --prefix target/phase38-test --no-save --ignore-scripts playwright-core@1.61.1
// node scripts/test-game-web.mjs dist/web [--gl] [--size=960x540] [--controls] [--mobile] [--graphics-only] [--game-data] [--defender]
// VELO_CHROMIUM can point to another installed Chromium executable.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, readFile, realpath } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { once } from "node:events";

const target = fileURLToPath(new URL("../target/", import.meta.url));
const { chromium } = createRequire(join(target, "phase38-test", "package.json"))("playwright-core");
const args = process.argv.slice(2);
const gl = args.includes("--gl");
const size = args.find(arg => arg.startsWith("--size="))?.slice(7);
if (size) assert.match(size, /^\d+x\d+$/);
const root = await realpath(resolve(args.find(arg => !arg.startsWith("--")) ?? "dist/web"));
const gameData = args.includes("--game-data");
const defender = args.includes("--defender");
const graphicsOnly = args.includes("--graphics-only") || gameData || defender;
const mobile = args.includes("--mobile");
const screenshot = join(target, (defender?"defender-web":gameData?"game-data-web":"phase38-web"+(graphicsOnly?"-3d":""))+(gl?"-gl":"")+(mobile?"-mobile":"")+".png");
const executablePath = process.env.VELO_CHROMIUM || [
    process.env.ProgramFiles && join(process.env.ProgramFiles, "Google", "Chrome", "Application", "chrome.exe"),
    process.env["ProgramFiles(x86)"] && join(process.env["ProgramFiles(x86)"], "Microsoft", "Edge", "Application", "msedge.exe"),
].find(path => path && existsSync(path));

const types = {
    html: "text/html; charset=utf-8", css: "text/css", js: "text/javascript",
    mjs: "text/javascript", wasm: "application/wasm", vpak: "application/octet-stream",
    png: "image/png", ico: "image/x-icon", svg: "image/svg+xml", json: "application/json"
};
const served = new Set();
const server = createServer(async (request, response) => {
    try {
        const path = new URL(request.url, "http://127.0.0.1").pathname;
        if (path === "/favicon.ico") return response.writeHead(204).end();
        const name = path === "/" ? "index.html" : path.slice(1);
        const type = types[name.split(".").pop()];
        if (request.method !== "GET" || !/^[\w-][\w.-]*$/.test(name) || typeof type !== "string") {
            return response.writeHead(404).end();
        }
        const file = await realpath(join(root, name));
        if (dirname(file) !== root) return response.writeHead(403).end();
        const bytes = await readFile(file);
        response.writeHead(200, { "Content-Type": type, "Content-Length": bytes.length }).end(bytes);
        served.add(name);
    } catch {
        response.writeHead(404).end();
    }
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const origin = "http://127.0.0.1:" + server.address().port;
const errors = [];
let browser, page;
try {
    browser = await chromium.launch({ executablePath, headless: true });
    const viewport = mobile ? { width: 390, height: 844 } : { width: 1360, height: 900 };
    page = await browser.newPage({ viewport, hasTouch: mobile, isMobile: mobile, deviceScaleFactor: mobile ? 2 : 1, serviceWorkers: "block" });
    page.setDefaultTimeout(45000);
    page.on("pageerror", e => errors.push(e.stack || e.message));
    page.on("console", msg => { if (msg.type() === "error") errors.push(msg.text()); });
    page.on("response", r => { if (r.status() >= 400) errors.push(r.status() + " " + r.url()); });
    page.on("requestfailed", r => errors.push(r.url() + " " + r.failure()?.errorText));
    await page.route("**/*", route => {
        const url = new URL(route.request().url());
        if (url.origin === origin || url.protocol === "data:") return route.continue();
        errors.push("Unexpected external request " + url.href);
        return route.abort();
    });
    await page.goto(origin + (gl ? "/?gl=1" : "/"));
    await page.locator("#start").waitFor({state:"visible"});
    assert.equal(await page.locator("progress").evaluate(el => el.value), 100);
    if (mobile) await page.locator("#start").tap();
    else await page.locator("#start").click();
    const canvas = page.locator("canvas#game");
    await canvas.waitFor({ state: "visible" });
    await page.locator("#cover").waitFor({ state: "hidden" });
    await page.waitForFunction(() => Number(document.querySelector("#stage").dataset.frames) >= 10);
    if (defender) {
        const { playDefender } = await import("./test-defender.mjs");
        await playDefender(page, canvas, target, mobile);
    }
    if (gameData) {
        // The game fixture writes two generations and rolls back to the
        // verified previous one. Reload once normally, then with a torn save.
        assert.equal(await page.title(), "Visit 1");
        for (const visit of [2, 3]) {
            const keys = await page.evaluate(() => Object.keys(localStorage)
                .filter(k => k.endsWith("/slot-profile.sav")));
            assert.equal(keys.length, 1);
            const key = keys[0];
            assert.ok(await page.evaluate(key => !!localStorage.getItem(key + ".bak"), key));
            if (visit === 3) {
                await page.evaluate(key => localStorage.setItem(key, "broken"), key);
            }
            await page.reload();
            await page.locator("#start").click();
            await page.waitForFunction(() => Number(document.querySelector("#stage").dataset.frames) >= 10);
            assert.equal(await page.title(), "Visit " + visit);
        }
        // A storage policy denial must become an ordinary Velo Err even
        // when the JavaScript getter itself throws. Scope it to this page.
        await page.addInitScript(() => Object.defineProperty(window, "localStorage", {
            get() { throw new DOMException("Storage disabled for test", "SecurityError"); },
        }));
        await page.reload();
        await page.locator("#start").click();
        await page.waitForFunction(() => Number(document.querySelector("#stage").dataset.frames) >= 10);
        assert.equal(await page.title(), "Visit -1");
    }
    const box = await canvas.boundingBox();
    assert.ok(box && box.width > 200 && box.x >= -1 && box.x + box.width <= viewport.width + 1);
    assert.ok(Math.abs((box.x * 2 + box.width) - viewport.width) < 3, "game is not horizontally centered");
    if (args.includes("--locales")) {
        for (const title of ["Star Ferry", "暮光航线"]) {
            if (mobile) await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height * 0.9);
            else await page.keyboard.press("KeyL");
            await page.waitForFunction(name => document.title === name, title);
        }
    }
    for (const file of ["game.wasm", "assets.vpak", "velo_play.js", "velo_play_bg.wasm"]) {
        assert.ok(served.has(file), "Missing request for " + file);
    }
    const before = await page.locator("#stage").evaluate(el => Number(el.dataset.sounds || 0));
    if (!graphicsOnly) {
        const touchPulse = mobile && args.includes("--locales");
        if (touchPulse) await page.touchscreen.tap(box.x + box.width/2, box.y + box.height/2);
        else await page.keyboard.down("Space");
        try {
            await page.waitForFunction(count => Number(document.querySelector("#stage").dataset.sounds) > count, before);
            // Verify non-silent PCM at the master bus, not just a play request.
            await page.waitForFunction(() => globalThis.VeloHost.control("peak", 0n, 0, 0) > 0.0001);
        } finally {
            if (!touchPulse) await page.keyboard.up("Space");
        }
    }
    const stats = await canvas.evaluate(el => {
        const { width, height } = el;
        const { frames, sounds, logicalSize } = document.querySelector("#stage").dataset;
        const backend = document.querySelector("#api").textContent.split("/")[0].trim();
        return { width, height, logicalSize, frames: Number(frames), sounds: Number(sounds), backend };
    });
    assert.ok(stats.width > 0 && stats.height > 0);
    if (size) {
        assert.equal(stats.logicalSize ?? stats.width + "x" + stats.height, size);
        const [width, height] = size.split("x").map(Number);
        assert.ok(Math.abs(box.width * height / width - box.height) <= 1, "distorted canvas");
        if (stats.logicalSize) {
            const dpi = await page.evaluate(() => devicePixelRatio);
            assert.ok(Math.abs(stats.width - box.width * dpi) <= 2 && Math.abs(stats.height - box.height * dpi) <= 2,
                "backing store must match physical pixels");
        }
    }
    assert.match(stats.backend, /^(WebGL2|WebGPU)$/);
    if (gl) assert.equal(stats.backend, "WebGL2");
    // Inspect the composited frame. Reading the GPU surface after present can
    // return transparent pixels even when the browser has displayed the frame.
    const pixels = await canvas.screenshot({ type: "png" });
    const colors = await page.evaluate(async encoded => {
        const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
        const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
        const ctx = new OffscreenCanvas(160, 90).getContext("2d");
        // Discard rounded borders and page decorations.
        const { width: w, height: h } = bitmap;
        ctx.drawImage(bitmap, w * 0.05, h * 0.05, w * 0.9, h * 0.9, 0, 0, 160, 90);
        bitmap.close();
        return new Set(new Uint32Array(ctx.getImageData(0, 0, 160, 90).data.buffer)).size;
    }, pixels.toString("base64"));
    assert.ok(colors >= 8, "Canvas appears empty (" + colors + " colors)");
    await page.waitForFunction(frame => Number(document.querySelector("#stage").dataset.frames) > frame, stats.frames);
    await mkdir(target, { recursive: true });
    await page.screenshot({ path: screenshot });
    if (args.includes("--controls")) {
        const volume = page.locator("#sound");
        const initial = await volume.getAttribute("aria-label");
        await volume.click();
        assert.notEqual(await volume.getAttribute("aria-label"), initial);
        await volume.click();
        assert.equal(await volume.getAttribute("aria-label"), initial);
        await page.locator("#full").click();
        await page.waitForFunction(() => document.fullscreenElement?.id === "stage");
        await page.evaluate(() => document.exitFullscreen());
        await page.waitForFunction(() => !document.fullscreenElement);
    }
    assert.deepEqual(errors, []);
    console.log(JSON.stringify({ mode: gl ? "gl" : "auto", mobile, ...stats, before, colors, screenshot }));
} catch (e) {
    if (page && !page.isClosed()) {
        console.error(await page.locator("body").innerText({ timeout: 1500 }).catch(() => ""));
        await page.screenshot({ path: screenshot, timeout: 3000 }).catch(() => {});
    }
    if (errors.length) console.error(errors);
    throw e;
} finally {
    await browser?.close();
    server.close();
    server.closeAllConnections();
}
