// A static server for the accessibility check (a11y.spec.mjs). The page
// loads app.js as a module, which a browser refuses over file://, so the
// check has to see the page over http the way a visitor does.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL(".", import.meta.url));
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".png": "image/png", ".txt": "text/plain", ".xml": "application/xml" };
const PORT = Number(process.env.PORT ?? 4317);

createServer(async (req, res) => {
  let path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^\/dbboard/, "");
  if (path.endsWith("/")) path += "index.html";
  if (path.includes("..")) return res.writeHead(400).end();
  try {
    const body = await readFile(join(ROOT, path));
    res.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream" }).end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(PORT, "127.0.0.1");
