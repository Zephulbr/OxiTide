// Shows the phone test page to a phone on the same network and writes down what it measures.
//   node serve.mjs [port]
// Throwaway (plan 2026-12-31-v2.1-phone-remote.md, step 2). It serves one page and takes one kind of short report.
// Nothing else on this PC can be reached through it, and only addresses of a private network are answered.
import { createServer } from "node:http";
import { appendFile, readFile, stat } from "node:fs/promises";
import { networkInterfaces } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const port = Number(process.argv[2] ?? 4180);
const results = path.join(here, "results.jsonl");
const LOCAL = /^(::ffff:)?(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)|^::1$/;

const server = createServer(async (req, res) => {
  const end = (code, body = "", type = "text/plain; charset=utf-8") => {
    res.writeHead(code, { "content-type": type, "cache-control": "no-store", "x-content-type-options": "nosniff" });
    res.end(body);
  };
  if (!LOCAL.test(req.socket.remoteAddress ?? "")) return end(403);
  if (req.method === "GET" && req.url.split("?")[0] === "/") {
    return end(200, await readFile(path.join(here, "page.html")), "text/html; charset=utf-8");
  }
  if (req.method === "POST" && req.url === "/report") {
    let body = "";
    for await (const part of req) { body += part; if (body.length > 4096) return end(413); }
    let report;
    try { report = JSON.parse(body); } catch { return end(400); }
    if (((await stat(results).catch(() => null))?.size ?? 0) > 2_000_000) return end(507);
    await appendFile(results, JSON.stringify({ at: new Date().toISOString(), ...report }) + "\n");
    console.log(new Date().toLocaleTimeString(), JSON.stringify(report).slice(0, 180));
    return end(204);
  }
  end(404);
});
server.on("error", (e) => { console.error(e.code === "EADDRINUSE" ? `Port ${port} is taken. Try: node serve.mjs ${port + 1}` : e.message); process.exit(1); });
// A second argument keeps it on this PC (127.0.0.1), for trying the page here.
server.listen(port, process.argv[3] ?? "0.0.0.0", () => {
  if (process.argv[3]) return console.log(`http://${process.argv[3]}:${port}`);
  const found = Object.values(networkInterfaces()).flat().filter((a) => a.family === "IPv4" && !a.internal && LOCAL.test(a.address));
  console.log("\nOn the phone (same Wi-Fi), open:\n");
  for (const a of found) console.log(`   http://${a.address}:${port}`);
  console.log("\nIf Windows asks whether Node.js may be reached from the network, allow it.\nCtrl+C stops it.\n");
});
