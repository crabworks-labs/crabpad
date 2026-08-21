// tedit 开发辅助：本地 crates registry 缓存代理
// 背景：沙箱受限令牌导致 schannel (Windows TLS) 无法工作，cargo 直接走 https 必败；
// Node 的 BoringSSL 栈正常。此代理监听纯 HTTP，cargo 通过 sparse+http 访问它，
// 代理用 Node fetch 从上游拉取索引/源码包并缓存到 .cache/registry。
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const PORT = 8787;
const CACHE = path.join(process.cwd(), '.cache', 'registry');
const UPSTREAM_INDEX = 'https://index.crates.io';
const UPSTREAM_DL = 'https://static.crates.io/crates';
const inFlight = new Map(); // cacheKey -> Promise<Buffer|null>

fs.mkdirSync(CACHE, { recursive: true });

async function fetchUpstream(url) {
  const res = await fetch(url, { redirect: 'follow', signal: AbortSignal.timeout(120000) });
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`upstream ${res.status} for ${url}`);
  return Buffer.from(await res.arrayBuffer());
}

function cachePath(key) {
  const p = key.replace(/^\/+/, '');
  const safe = path.normalize(p).split(path.sep).filter((s) => s !== '..' && s !== '.');
  return path.join(CACHE, ...safe);
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  const raw = decodeURIComponent(url.pathname);
  const key = raw.startsWith('/index/') ? raw.slice('/index'.length) : raw.slice('/crates'.length);
  try {
    if (raw === '/index/config.json') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ dl: `http://127.0.0.1:${PORT}/crates`, api: null }));
      return;
    }
    const file = cachePath(key);
    if (fs.existsSync(file)) {
      res.writeHead(200, { 'content-type': raw.endsWith('.crate') ? 'application/octet-stream' : 'text/plain; charset=utf-8' });
      res.end(fs.readFileSync(file));
      return;
    }
    let upstream;
    if (raw.startsWith('/index/')) {
      upstream = UPSTREAM_INDEX + key;
    } else {
      // cargo 请求 {dl}/{name}/{version}/download → 映射到 static.crates.io 的 {name}-{version}.crate
      const parts = key.split('/').filter(Boolean); // [name, version, "download"]
      if (parts.length >= 3 && parts[2] === 'download') {
        upstream = `${UPSTREAM_DL}/${parts[0]}/${parts[0]}-${parts[1]}.crate`;
      } else {
        upstream = UPSTREAM_DL + key;
      }
    }
    let task = inFlight.get(key);
    if (!task) {
      task = fetchUpstream(upstream)
        .catch((e) => { console.error(`fetch fail ${upstream}: ${e.message}`); return null; })
        .finally(() => inFlight.delete(key));
      inFlight.set(key, task);
    }
    const data = await task;
    if (data === null) { res.writeHead(404); res.end('not found'); return; }
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, data);
    res.writeHead(200, { 'content-type': raw.endsWith('.crate') ? 'application/octet-stream' : 'text/plain; charset=utf-8' });
    res.end(data);
    console.log(`cached ${key} (${data.length} bytes)`);
  } catch (e) {
    console.error(`handler error: ${e.message}`);
    res.writeHead(502); res.end('proxy error');
  }
});

server.listen(PORT, '127.0.0.1', () => console.log(`registry proxy on http://127.0.0.1:${PORT} (cache: ${CACHE})`));
