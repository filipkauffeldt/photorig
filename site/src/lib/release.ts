import releaseData from "../data/release.json";

export type ReleaseAsset = { name: string; size: number; browser_download_url: string };
export type Release = { tag_name: string; published_at: string; html_url: string; assets: ReleaseAsset[] };

export const bakedRelease: Release = releaseData;

export function releaseVersion(release: Release): string {
  return release.tag_name.replace(/^v/, "");
}

export function releaseAssetsMatching(release: Release, pattern: string): ReleaseAsset[] {
  const assetNamePattern = new RegExp(pattern, "i");
  return release.assets.filter((asset) => assetNamePattern.test(asset.name));
}

export function isNewerRelease(candidate: Release, currentVersion: string): boolean {
  const candidateParts = numericVersionParts(releaseVersion(candidate));
  const currentParts = numericVersionParts(currentVersion);
  if (!candidateParts || !currentParts) return releaseVersion(candidate) !== currentVersion;
  const length = Math.max(candidateParts.length, currentParts.length);
  for (let index = 0; index < length; index += 1) {
    const difference = (candidateParts[index] ?? 0) - (currentParts[index] ?? 0);
    if (difference !== 0) return difference > 0;
  }
  return false;
}

function numericVersionParts(version: string): number[] | null {
  const parts = version.split(".").map(Number);
  return parts.every((part) => Number.isInteger(part) && part >= 0) ? parts : null;
}
