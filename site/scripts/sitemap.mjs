import { readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const distPath = resolve(dirname(fileURLToPath(import.meta.url)), "..", "dist");
const indexXml = await readFile(resolve(distPath, "sitemap-index.xml"), "utf8");
const sitemapPaths = [...indexXml.matchAll(/<loc>([^<]+)<\/loc>/g)].map(
  ([, location]) => new URL(location).pathname.slice(1),
);
const urlEntries = [];
for (const sitemapPath of sitemapPaths) {
  const sitemapXml = await readFile(resolve(distPath, sitemapPath), "utf8");
  urlEntries.push(...[...sitemapXml.matchAll(/<url>[\s\S]*?<\/url>/g)].map(([entry]) => entry));
}
const sitemapXml = `<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${urlEntries.join("")}</urlset>\n`;
await writeFile(resolve(distPath, "sitemap.xml"), sitemapXml);
console.log(`Wrote sitemap.xml with ${urlEntries.length} pages.`);
