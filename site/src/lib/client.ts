import { isNewerRelease, releaseVersion } from "./release";
import type { Release } from "./release";

const latestReleaseApi = "https://api.github.com/repos/filipkauffeldt/photorig/releases/latest";
const keyPlatformStorageKey = "photorig-key-platform";

export type Platform = "windows" | "mac" | "linux";
export type KeyPlatform = "windows" | "mac";

export function visitorPlatform(): Platform {
  const userAgent = navigator.userAgent;
  if (/Mac/.test(userAgent)) return "mac";
  if (/Linux/.test(userAgent) && !/Android/.test(userAgent)) return "linux";
  return "windows";
}

export function showKeysForThisPlatform() {
  showKeysFor(rememberedKeyPlatform() ?? (visitorPlatform() === "mac" ? "mac" : "windows"));
}

export function showKeysFor(keyPlatform: KeyPlatform) {
  for (const key of document.querySelectorAll<HTMLElement>("kbd[data-windows]")) {
    key.textContent = key.dataset[keyPlatform] ?? key.textContent;
  }
  for (const toggle of document.querySelectorAll<HTMLElement>("[data-key-platform]")) {
    toggle.classList.toggle("on", toggle.dataset.keyPlatform === keyPlatform);
  }
}

export function rememberKeyPlatform(keyPlatform: KeyPlatform) {
  try {
    localStorage.setItem(keyPlatformStorageKey, keyPlatform);
  } catch {}
}

function rememberedKeyPlatform(): KeyPlatform | null {
  try {
    const stored = localStorage.getItem(keyPlatformStorageKey);
    return stored === "mac" || stored === "windows" ? stored : null;
  } catch {
    return null;
  }
}

let latestRelease: Promise<Release | null> | null = null;

export function fetchLatestRelease(): Promise<Release | null> {
  latestRelease ??= fetch(latestReleaseApi, { headers: { Accept: "application/vnd.github+json" } })
    .then((response) => (response.ok ? (response.json() as Promise<Release>) : null))
    .catch(() => null);
  return latestRelease;
}

export function bakedReleaseVersion(): string {
  return document.body.dataset.releaseVersion ?? "";
}

export async function showLatestReleaseVersion() {
  const release = await fetchLatestRelease();
  if (!release || !isNewerRelease(release, bakedReleaseVersion())) return;
  for (const element of document.querySelectorAll("[data-latest-version]")) {
    element.textContent = releaseVersion(release);
  }
}
