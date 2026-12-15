import { defineConfig } from "astro/config";
import sitemap from "@astrojs/sitemap";

// Fully static, zero-JS-by-default output. CSS is inlined into the HTML so the
// first paint needs exactly one request (plus the two preloaded font files).
// The sitemap integration generates /sitemap-index.xml (+ sitemap-0.xml) at
// build time, so every new page in src/pages is picked up automatically.
export default defineConfig({
  site: "https://ntulearn.krtk.app",
  output: "static",
  compressHTML: true,
  integrations: [
    sitemap({
      lastmod: new Date("2026-12-15"),
      filter: (page) => !page.includes("/404"),
    }),
  ],
  build: {
    inlineStylesheets: "always",
    assets: "_assets",
  },
});
