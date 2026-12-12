import { writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const siteRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const releaseDataPath = resolve(siteRoot, "src/data/release.json");
const latestReleaseApi = "https://api.github.com/repos/filipkauffeldt/photorig/releases/latest";

try {
  const release = await fetchLatestRelease();
  writeFileSync(releaseDataPath, `${JSON.stringify(release, null, 2)}\n`);
  console.log(`Wrote release ${release.tag_name} to src/data/release.json.`);
} catch (error) {
  console.warn(`Could not fetch the latest release, keeping the committed snapshot. ${error}`);
}

async function fetchLatestRelease() {
  const response = await fetch(latestReleaseApi, {
    headers: requestHeaders(),
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) throw new Error(`GitHub returned ${response.status} ${response.statusText}`);
  return releaseFromResponse(await response.json());
}

function requestHeaders() {
  const headers = { Accept: "application/vnd.github+json", "User-Agent": "photorig-site" };
  if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  return headers;
}

function releaseFromResponse(response) {
  return {
    tag_name: requiredString(response.tag_name, "tag_name"),
    published_at: requiredString(response.published_at, "published_at"),
    html_url: requiredString(response.html_url, "html_url"),
    assets: releaseAssets(response.assets),
  };
}

function requiredString(value, field) {
  if (typeof value !== "string" || value === "") throw new Error(`Release has no ${field}`);
  return value;
}

function releaseAssets(assets) {
  if (!Array.isArray(assets)) throw new Error("Release has no assets");
  return assets.map((asset) => ({
    name: requiredString(asset.name, "asset name"),
    size: requiredSize(asset.size),
    browser_download_url: requiredString(asset.browser_download_url, "asset download URL"),
  }));
}

function requiredSize(value) {
  if (!Number.isInteger(value) || value < 0) throw new Error("Release asset has no size");
  return value;
}
