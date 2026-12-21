// Interact with the shipped browser game, without injecting guest inputs or scores.
import assert from "node:assert/strict";
import { join } from "node:path";

export async function playDefender(page, canvas, target, mobile) {
    const box = await canvas.boundingBox();
    const step = async (n = 4) => {
        const frame = await page.locator("#stage").evaluate(el => Number(el.dataset.frames));
        await page.waitForFunction(min => Number(document.querySelector("#stage").dataset.frames) >= min, frame + n, {timeout: 10000});
    };
    const tap = async (x, y) => {
        const px = box.x + x * box.width / 1280;
        const py = box.y + y * box.height / 720;
        if (mobile) await page.touchscreen.tap(px, py);
        else await page.mouse.click(px, py);
        await step();
    };
    const snap = async name => {
        if (!mobile) await canvas.screenshot({ path: join(target, "defender-" + name + ".png") });
    };
    await snap("title");
    await tap(200, 497);
    await tap(614, 240);
    await tap(730, 329);
    assert.match(await page.title(), /KEEPERS/);
    await snap("settings");
    await tap(654, 546);
    await tap(208, 565);
    await snap("ranks");
    await tap(670, 552);
    await page.reload();
    if (mobile) await page.locator("#start").tap();
    else await page.locator("#start").click();
    await step(10);
    assert.match(await page.title(), /KEEPERS/);
    await tap(1150, 60);
    await tap(215, 410);
    await snap("campaign");
    await tap(244, 265);
    assert.match(await page.title(), /风铃草原/);
    await tap(292, 335);
    await tap(292, 335);
    await snap("upgrade");
    await tap(1089, 262);
    await tap(1138, 297);
    await tap(408, 451);
    await tap(1148, 642);
    await tap(1051, 38);
    await step(75);
    await snap("battle");
    await tap(1139, 536);
    await tap(226, 277);
    await snap("cast");
    await tap(1186, 38);
    assert.match(await page.title(), /暂停/);
    await tap(646, 383);
    await step(20);
    assert.match(await page.title(), /风铃草原/);
    assert.ok(await page.locator("#stage").evaluate(el => Number(el.dataset.sounds)) > 3);
    await page.waitForFunction(() => globalThis.VeloHost.control("peak", 0n, 0, 0) > 0.0001);
}
