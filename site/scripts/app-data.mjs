import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const siteRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repositoryRoot = resolve(siteRoot, "..");
const appDataPath = resolve(siteRoot, "src/data/app.json");
const sources = {
  cargoToml: "Cargo.toml",
  keymap: "crates/core/src/keymap.rs",
  actionNames: "crates/app/src/action_names.rs",
};

const mode = process.argv[2];
if (mode !== "write" && mode !== "check") {
  console.error("Usage: node scripts/app-data.mjs write|check");
  process.exit(2);
}

if (!appSourcesAvailable()) {
  console.log("App sources not found next to the site; using the committed src/data/app.json.");
  process.exit(0);
}

const appData = `${JSON.stringify(readAppData(), null, 2)}\n`;
if (mode === "write") {
  writeFileSync(appDataPath, appData);
} else if (!existsSync(appDataPath) || readFileSync(appDataPath, "utf8") !== appData) {
  console.error("src/data/app.json is out of date with the app. Run `pnpm app-data` and commit the result.");
  process.exit(1);
}

function appSourcesAvailable() {
  return Object.values(sources).every((path) => existsSync(resolve(repositoryRoot, path)));
}

function readSource(name) {
  return readFileSync(resolve(repositoryRoot, sources[name]), "utf8");
}

function readAppData() {
  return {
    version: workspaceVersion(readSource("cargoToml")),
    defaultBindings: defaultBindings(readSource("keymap")),
    actionNames: actionNames(readSource("actionNames")),
  };
}

function workspaceVersion(cargoToml) {
  const workspacePackage = cargoToml.split("[workspace.package]")[1] ?? "";
  const version = workspacePackage.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
  if (!version) throw new Error("No version under [workspace.package] in Cargo.toml");
  return version;
}

function defaultBindings(keymapSource) {
  const defaultsBody = keymapSource.split("fn default_bindings")[1];
  if (!defaultsBody) throw new Error("default_bindings not found in keymap.rs");
  const bindings = [...defaultsBody.matchAll(/\(\s*"([^"]+)"\s*,\s*(\w+)\s*\)/g)].map(([, chord, action]) => ({ chord, action }));
  if (bindings.length === 0) throw new Error("No default bindings parsed from keymap.rs");
  return bindings;
}

function actionNames(namesSource) {
  const pairs = [...namesSource.matchAll(/\(\s*Action::(\w+)\s*,\s*"([^"]+)"\s*,?\s*\)/g)];
  if (pairs.length === 0) throw new Error("No action names parsed from action_names.rs");
  return Object.fromEntries(pairs.map(([, action, name]) => [action, name]));
}
