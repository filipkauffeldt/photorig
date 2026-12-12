# photorig.app

Static site built with [Astro](https://astro.build) and served by nginx.

```sh
cd site
pnpm install
pnpm dev      # http://localhost:4321
pnpm build    # writes dist/
```

## Data from the app

The default shortcuts and their names come from the app's source: `crates/core/src/keymap.rs`
and `crates/app/src/action_names.rs`. `pnpm app-data` copies them into `src/data/app.json`,
which is committed so the site builds from this folder alone.

`pnpm dev` refreshes that file. `pnpm build` fails when it is out of date, so run `pnpm app-data`
and commit the result after changing the keymap. The build also fails if a bound action is missing
from a group in `src/lib/keymap.ts`.

## Release data

The version and the download links come from the latest GitHub release. `pnpm build` runs
`scripts/latest-release.mjs`, which fetches it (using `GITHUB_TOKEN` if set) and writes
`src/data/release.json`. When the fetch fails, the build keeps using the committed snapshot, so
the pages always show a real version and direct downloads without JavaScript.

Run `pnpm release-data` to refresh the snapshot after a release and commit the result.

In the browser, the version and links are replaced when GitHub reports a newer release than the
committed snapshot.

## Deploy

The image builds from this folder only:

```sh
docker build -t photorig-site site
docker run -p 8080:80 photorig-site
```

In Dokploy, create an application from this repository with build type Dockerfile, Docker file
`site/Dockerfile` and Docker context path `site`. Point the domain at container port 80.

## Link previews

Every page carries Open Graph and Twitter card tags with its own title and description, and
shares `public/og.png` (1200 × 630). That image and the PNG icons (`favicon-32.png`,
`apple-touch-icon.png`) are rendered from `scripts/share-image.html` and `public/favicon.svg`:

```sh
pnpm exec playwright-core install chromium   # once per machine
pnpm share-images
```

Run it again after changing the screenshot, the tagline or the icon, and commit the PNGs.

## Screenshot

`public/screenshot.png` uses the app's synthetic photos:

```sh
cargo build -p photorig-app
./target/debug/photorig --synthetic 60 --config "$(mktemp -d)" --settle --snap site/public/screenshot.png
```
