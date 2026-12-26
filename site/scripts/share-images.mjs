import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";

const siteRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const publicFolder = resolve(siteRoot, "public");
const iconSvg = readFileSync(resolve(publicFolder, "favicon.svg"), "utf8");

const browser = await launchChromium();
try {
  await renderCompressedScreenshot(browser);
  await renderShareImage(browser);
  await renderIcon(browser, { size: 32, padding: 0, background: "transparent", file: "favicon-32.png" });
  await renderIcon(browser, { size: 180, padding: 22, background: "#161617", file: "apple-touch-icon.png" });
} finally {
  await browser.close();
}

async function launchChromium() {
  try {
    return await chromium.launch();
  } catch (error) {
    console.error("No Chromium for playwright-core. Run `pnpm exec playwright-core install chromium` once.");
    throw error;
  }
}

async function renderCompressedScreenshot(browser) {
  const pngBase64 = readFileSync(resolve(publicFolder, "screenshot.png")).toString("base64");
  const page = await browser.newPage();
  const dataUrl = await page.evaluate(async (base64) => {
    const image = new Image();
    image.src = `data:image/png;base64,${base64}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    canvas.getContext("2d").drawImage(image, 0, 0);
    return canvas.toDataURL("image/webp", 0.92);
  }, pngBase64);
  writeFileSync(resolve(publicFolder, "screenshot.webp"), Buffer.from(dataUrl.split(",")[1], "base64"));
  await page.close();
}

async function renderShareImage(browser) {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
  await page.goto(pathToFileURL(resolve(siteRoot, "scripts/share-image.html")).href);
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: resolve(publicFolder, "og.png") });
  await page.close();
}

async function renderIcon(browser, { size, padding, background, file }) {
  const page = await browser.newPage({ viewport: { width: size, height: size } });
  const iconMarkup = iconSvg.replace("<svg ", `<svg width="${size - padding * 2}" height="${size - padding * 2}" `);
  await page.setContent(
    `<body style="margin:0;width:${size}px;height:${size}px;display:grid;place-items:center;background:${background}">${iconMarkup}</body>`,
  );
  await page.screenshot({ path: resolve(publicFolder, file), omitBackground: background === "transparent" });
  await page.close();
}
