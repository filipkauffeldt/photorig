import appData from "../data/app.json";

export const githubRepository = "filipkauffeldt/photorig";
export const githubUrl = `https://github.com/${githubRepository}`;
export const releasesUrl = `${githubUrl}/releases`;
export const issuesUrl = `${githubUrl}/issues`;

export function workspaceVersion(): string {
  return appData.version;
}
