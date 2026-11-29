import { createReadStream } from "node:fs";
import { realpath, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const contentTypes = new Map([
  [".css", "text/css; charset=utf-8"],
  [".html", "text/html; charset=utf-8"],
  [".js", "text/javascript; charset=utf-8"],
  [".json", "application/json; charset=utf-8"],
  [".png", "image/png"],
  [".svg", "image/svg+xml"],
]);

function resolveBind(value) {
  const bind = value || "127.0.0.1:4173";
  const bracketed = /^\[([^\]]+)\]:(\d+)$/u.exec(bind);
  const plain = /^([^:]+):(\d+)$/u.exec(bind);
  const match = bracketed ?? plain;
  if (!match) throw new Error("SDKWORK_VM_CONSOLE_BIND must use host:port syntax");
  const port = Number(match[2]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error("SDKWORK_VM_CONSOLE_BIND port is invalid");
  }
  if (!new Set(["127.0.0.1", "localhost", "::1", "[::1]"]).has(match[1])) {
    throw new Error("the local console preview must bind to a loopback address");
  }
  return { host: match[1], port };
}

async function readRequestBody(request, limitBytes = 1024 * 1024) {
  const chunks = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > limitBytes) return null;
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

async function proxyRequest(request, response, pathname, search) {
  const match = /^\/__sdkwork\/proxy\/(vm|compute)(\/.*)$/u.exec(pathname);
  if (!match || !["GET", "POST"].includes(request.method ?? "")) {
    response.writeHead(404).end();
    return;
  }

  const service = match[1];
  const baseUrl = service === "vm"
    ? process.env.SDKWORK_VM_SERVICE_HTTP_URL
    : process.env.SDKWORK_VM_COMPUTE_API_URL;
  if (!baseUrl) {
    response.writeHead(503, { "Content-Type": "application/problem+json" })
      .end(JSON.stringify({ detail: "Upstream service is not configured" }));
    return;
  }

  let target;
  try {
    const upstreamBase = new URL(baseUrl);
    if (!['http:', 'https:'].includes(upstreamBase.protocol)
      || upstreamBase.username
      || upstreamBase.password) {
      throw new Error("unsupported upstream URL");
    }
    target = new URL(match[2], upstreamBase);
    target.search = search;
  } catch {
    response.writeHead(503).end();
    return;
  }
  const allowedPath = service === "vm"
    ? target.pathname.startsWith("/internal/v3/api/vm/") || target.pathname === "/healthz"
    : target.pathname.startsWith("/internal/v3/api/compute/");
  if (!allowedPath) {
    response.writeHead(404).end();
    return;
  }

  const headers = new Headers();
  for (const name of [
    "accept",
    "authorization",
    "content-type",
    "x-sdkwork-ingress-token",
    "access-token",
  ]) {
    const value = request.headers[name];
    if (typeof value === "string") headers.set(name, value);
  }

  let body;
  if (request.method === "POST") {
    body = await readRequestBody(request);
    if (body === null) {
      response.writeHead(413).end();
      return;
    }
  }

  let upstream;
  try {
    upstream = await fetch(target, {
      method: request.method,
      headers,
      body,
      signal: AbortSignal.timeout(15000),
    });
  } catch {
    response.writeHead(502, { "Content-Type": "application/problem+json" })
      .end(JSON.stringify({ detail: "Upstream service is unavailable" }));
    return;
  }

  try {
    const responseHeaders = { "Cache-Control": "no-store" };
    const contentType = upstream.headers.get("content-type");
    if (contentType) responseHeaders["Content-Type"] = contentType;
    const responseBody = Buffer.from(await upstream.arrayBuffer());
    if (responseBody.length > 8 * 1024 * 1024) {
      response.writeHead(502).end();
      return;
    }
    response.writeHead(upstream.status, responseHeaders).end(responseBody);
  } catch {
    response.writeHead(502).end();
  }
}

async function resolveRequestFile(urlPath) {
  let decoded;
  try {
    decoded = decodeURIComponent(urlPath);
  } catch {
    return null;
  }
  if (decoded.includes("\\") || decoded.includes("\0")) return null;
  const requestedPath = decoded.endsWith("/") ? `${decoded}index.html` : decoded;
  const candidate = resolve(root, `.${requestedPath}`);
  const candidateRelative = relative(root, candidate);
  if (candidateRelative === ".." || candidateRelative.startsWith(`..${sep}`)) return null;

  try {
    const canonicalPath = await realpath(candidate);
    const canonicalRelative = relative(root, canonicalPath);
    if (canonicalRelative === ".." || canonicalRelative.startsWith(`..${sep}`)) return null;
    if (!(await stat(canonicalPath)).isFile()) return null;
    return canonicalPath;
  } catch {
    return null;
  }
}

const server = createServer(async (request, response) => {
  let pathname;
  try {
    pathname = new URL(request.url ?? "/", "http://localhost").pathname;
  } catch {
    response.writeHead(400).end();
    return;
  }
  const isProxy = pathname.startsWith("/__sdkwork/proxy/");
  if (request.method !== "GET" && request.method !== "HEAD"
    && !(isProxy && request.method === "POST")) {
    response.writeHead(405, { Allow: isProxy ? "GET, POST" : "GET, HEAD" }).end();
    return;
  }
  if (isProxy) {
    await proxyRequest(request, response, pathname, new URL(request.url ?? "/", "http://localhost").search);
    return;
  }
  if (pathname === "/__sdkwork/config.json" && request.method === "GET") {
    response.writeHead(200, {
      "Cache-Control": "no-store",
      "Content-Type": "application/json; charset=utf-8",
      "X-Content-Type-Options": "nosniff",
    });
    response.end(JSON.stringify({
      vmBaseUrl: process.env.SDKWORK_VM_SERVICE_HTTP_URL ?? "http://127.0.0.1:4810",
      computeBaseUrl: process.env.SDKWORK_VM_COMPUTE_API_URL ?? "http://127.0.0.1:4710",
      proxyEnabled: true,
    }));
    return;
  }
  const filePath = await resolveRequestFile(pathname);
  if (!filePath) {
    response.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" }).end("Not found");
    return;
  }
  response.writeHead(200, {
    "Cache-Control": "no-store",
    "Content-Type": contentTypes.get(extname(filePath)) ?? "application/octet-stream",
    "X-Content-Type-Options": "nosniff",
  });
  if (request.method === "HEAD") response.end();
  else createReadStream(filePath).pipe(response);
});

server.on("error", (error) => {
  process.stderr.write(`SDKWORK VM console server failed: ${error.message}\n`);
  process.exitCode = 1;
});

const bind = resolveBind(process.env.SDKWORK_VM_CONSOLE_BIND);
server.listen(bind.port, bind.host, () => {
  process.stdout.write(`SDKWORK VM console preview listening on http://${bind.host}:${bind.port}\n`);
});
