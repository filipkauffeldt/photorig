# photorig.app

Static site built with [Astro](https://astro.build) and served by nginx.

```sh
cd site
pnpm install
pnpm dev      # http://localhost:4321
pnpm build    # writes dist/
```

## Data from the app

The version, the default shortcuts and their names come from the app's source:
`Cargo.toml`, `crates/core/src/keymap.rs` and `crates/app/src/action_names.rs`. `pnpm app-data`
copies them into `src/data/app.json`, which is committed so the site builds from this folder
alone.

`pnpm dev` refreshes that file. `pnpm build` fails when it is out of date, so run `pnpm app-data`
and commit the result after changing the keymap or bumping the version. The build also fails if a
bound action is missing from a group in `src/lib/keymap.ts`.

In the browser, the version is replaced by the latest GitHub release when there is one.

## Deploy

The image builds from this folder only:

```sh
docker build -t photorig-site site
docker run -p 8080:80 photorig-site
```

In Dokploy, create an application from this repository with build type Dockerfile, Docker file
`site/Dockerfile` and Docker context path `site`. Point the domain at container port 80.

## Screenshot

`public/screenshot.png` uses the app's synthetic photos:

```sh
cargo build -p photorig-app
./target/debug/photorig --synthetic 60 --config "$(mktemp -d)" --settle --snap site/public/screenshot.png
```
