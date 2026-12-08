import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://photorig.app",
  trailingSlash: "never",
  build: { format: "file" },
  devToolbar: { enabled: false },
});
