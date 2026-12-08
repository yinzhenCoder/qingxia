import { createServer } from 'node:http'
import { createHash, timingSafeEqual } from 'node:crypto'
import { createReadStream, existsSync, mkdirSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { extname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { DatabaseSync } from 'node:sqlite'

const root = fileURLToPath(new URL('.', import.meta.url))
const defaultDownloadOrigin = 'https://downloads.msfpswlai.cn'
const contentTypes = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8', '.json': 'application/json; charset=utf-8',
  '.ico': 'image/x-icon', '.svg': 'image/svg+xml', '.woff2': 'font/woff2',
  '.woff': 'font/woff', '.png': 'image/png'
}
const hash = value => createHash('sha256').update(value).digest()
const pageSize = 30
const escapeHtml = text => String(text).replace(/[&<>"']/g, char =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char])

function staticIndex(dir) {
  const index = new Map()
  function walk(folder, prefix) {
    for (const entry of readdirSync(folder, { withFileTypes: true })) {
      const path = join(folder, entry.name)
      const name = prefix + '/' + entry.name
      if (entry.isDirectory()) { walk(path, name); continue }
      if (!entry.isFile()) continue
      const ext = extname(name)
      const item = { path, type: contentTypes[ext] ?? 'application/octet-stream', size: statSync(path).size }
      if (ext === '.html') {
        const scripts = [...readFileSync(path, 'utf8').matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)]
          .filter(([, attrs, script]) => !/\bsrc\s*=/.test(attrs) && script.trim())
          .map(([, , script]) => "'sha256-" + hash(script).toString('base64') + "'")
        item.csp = [
          "default-src 'self'",
          ["script-src 'self' https://analytics.msfpswlai.cn/script.js", ...scripts].join(' '),
          "connect-src 'self' https://analytics.msfpswlai.cn",
          "style-src 'self' 'unsafe-inline'",
          "img-src 'self' data:",
          "font-src 'self' data:",
          "frame-ancestors 'none'",
          "object-src 'none'",
          "base-uri 'none'",
          "form-action 'self'"
        ].join('; ')
        index.set(name.endsWith('/index.html') ? name.slice(0, -10) : name.slice(0, -5), item)
      }
      index.set(name, item)
    }
  }
  walk(dir, '')
  return index
}

function limiter(max, interval) {
  const entries = new Map()
  let sweepAt = 0
  const consume = key => {
    const now = Date.now()
    if (now >= sweepAt) {
      for (const [key, item] of entries) if (item.until <= now) entries.delete(key)
      sweepAt = now + 60_000
    }
    const item = entries.get(key)
    if (!item || item.until <= now) {
      if (!item && entries.size >= 16_384) return false
      entries.set(key, { count: 1, until: now + interval })
      return true
    }
    if (item.count >= max) return false
    item.count++
    return true
  }
  consume.blocked = key => {
    const item = entries.get(key)
    return item && item.until > Date.now() && item.count >= max
  }
  return consume
}

const httpError = (code, message) => Object.assign(new Error(message), { code })

async function readSubmission(req) {
  if (req.headers['content-type']?.split(';')[0].trim().toLowerCase() !== 'application/json')
    throw httpError(415, '请使用 JSON 提交留言。')
  const limit = 16_384
  const chunks = []
  let size = 0
  if (Number(req.headers['content-length']) > limit) throw httpError(413, '留言内容过长。')
  for await (const chunk of req.iterator({ destroyOnReturn: false })) {
    size += chunk.length
    if (size > limit) throw httpError(413, '留言内容过长。')
    chunks.push(chunk)
  }
  let body
  try { body = JSON.parse(Buffer.concat(chunks).toString('utf8')) }
  catch { throw httpError(400, '留言格式有误。') }
  const title = typeof body?.title === 'string' && body.title.trim()
  const details = typeof body?.details === 'string' && body.details.trim()
  if (!title || title.length > 80 || !details || details.length > 2000 || /[\u0000-\u0008\u000b\u000c\u000e-\u001f]/.test(title + details))
    throw httpError(422, '请填写工具名称（最多 80 字）和使用场景（最多 2000 字）。')
  return { title, details }
}

function adminPage(rows, before) {
  const shown = rows.slice(0, pageSize)
  const items = shown.map(row => `<article><header><span>#${row.id}</span><time>${escapeHtml(row.created_at)} UTC</time></header>
    <h2>${escapeHtml(row.title)}</h2><p>${escapeHtml(row.details)}</p></article>`).join('')
  return `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>工具留言 · 轻匣管理</title><link rel="icon" href="/qingxia.ico"><style>
    *{box-sizing:border-box}body{margin:0;background:#f5f8f5;color:#203731;font:16px/1.7 "Segoe UI","Microsoft YaHei",sans-serif}main{max-width:840px;margin:3rem auto;padding:0 1.2rem}h1{font-size:2rem;letter-spacing:-.04em}article{padding:1.2rem;margin:1rem 0;background:white;border:1px solid #d4e0d7;border-radius:10px}header,nav{display:flex;align-items:center;justify-content:space-between;gap:1em}header{color:#4d655b;font-size:.86rem}h2{margin:.65rem 0 .4rem;font-size:1.1rem;overflow-wrap:anywhere}p{margin:0;white-space:pre-wrap;overflow-wrap:anywhere}a{color:#126555}nav{justify-content:flex-start}
    </style></head><body><main><header><a href="/">轻匣</a><span>管理后台</span></header><h1>工具留言</h1>${items || '<p>暂无留言。</p>'}
    <nav>${before ? '<a href="/admin">最新留言</a>' : ''}${rows.length > pageSize ? `<a href="/admin?before=${shown.at(-1).id}">更早的留言 →</a>` : ''}</nav></main></body></html>`
}

export function createSite({
  dist = join(root, 'docs/.vitepress/dist'), dataDir = join(root, 'data'),
  origin = 'https://qingxia.msfpswlai.cn', adminPassword, trustLocalProxy = false,
  downloadOrigin = defaultDownloadOrigin
} = {}) {
  if (new URL(origin).origin !== origin) throw new Error('SITE_ORIGIN 应为包含协议且没有尾斜杠的完整源地址。')
  const downloadURL = new URL(downloadOrigin)
  if (downloadURL.protocol !== 'https:' || downloadURL.username || downloadURL.password || downloadURL.origin !== downloadOrigin)
    throw new Error('DOWNLOAD_ORIGIN 应为不含路径、凭据和尾斜杠的 HTTPS 源地址。')
  const download = `${downloadOrigin}/qingxia/latest/QingXia.exe`
  if (adminPassword && adminPassword.length < 16) throw new Error('ADMIN_PASSWORD 至少需要 16 个字符。')
  if (!existsSync(join(dist, 'index.html'))) throw new Error('请先运行 npm run build 构建站点。')
  const files = staticIndex(dist)
  mkdirSync(dataDir, { recursive: true, mode: 0o700 })
  const db = new DatabaseSync(join(dataDir, 'feedback.sqlite'))
  db.exec(`PRAGMA journal_mode=WAL;
    PRAGMA busy_timeout=3000;
    CREATE TABLE IF NOT EXISTS feedback(id INTEGER PRIMARY KEY, title TEXT NOT NULL,
    details TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)`)
  const insert = db.prepare('INSERT INTO feedback(title, details) VALUES (?, ?)')
  const list = db.prepare('SELECT * FROM feedback WHERE id < ? ORDER BY id DESC LIMIT ?')
  const allowFeedback = limiter(5, 3_600_000)
  const allowFailure = limiter(8, 900_000)
  const credentials = adminPassword && hash('Basic ' + Buffer.from('admin:' + adminPassword).toString('base64'))
  const server = createServer({ requestTimeout: 15_000, headersTimeout: 10_000 }, async (req, res) => {
    res.setHeader('X-Content-Type-Options', 'nosniff')
    res.setHeader('Referrer-Policy', 'same-origin')
    res.setHeader('X-Frame-Options', 'DENY')
    res.setHeader('Cache-Control', 'no-store')
    const send = (code, type, body) => {
      res.writeHead(code, { 'Content-Type': type })
      res.end(req.method === 'HEAD' ? undefined : body)
    }
    try {
      const url = new URL(req.url, origin)
      const path = url.pathname
      const peer = req.socket.remoteAddress || ''
      const ip = trustLocalProxy && ['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(peer)
        ? String(req.headers['x-real-ip'] || peer).slice(0, 64) : peer
      if (path === '/api/feedback') {
        if (req.method !== 'POST') { res.setHeader('Allow', 'POST'); throw httpError(405, '请通过留言页提交。') }
        if (req.headers.origin !== origin) throw httpError(403, '请从本站留言页提交。')
        const { title, details } = await readSubmission(req)
        if (!allowFeedback(ip)) throw httpError(429, '提交次数较多，请在一小时后重试。')
        const { lastInsertRowid } = insert.run(title, details)
        send(201, contentTypes['.json'], JSON.stringify({ id: Number(lastInsertRowid) }))
        return
      }
      if (!['GET', 'HEAD'].includes(req.method)) { res.setHeader('Allow', 'GET, HEAD'); throw httpError(405, '请求方法不支持。') }
      if (path === '/admin' || path === '/admin/') {
        res.setHeader('X-Robots-Tag', 'noindex, nofollow')
        if (!credentials) throw httpError(503, '管理后台尚未启用。')
        if (allowFailure.blocked(ip)) throw httpError(429, '请稍后重新登录。')
        if (!timingSafeEqual(credentials, hash(req.headers.authorization ?? ''))) {
          if (req.headers.authorization && !allowFailure(ip)) throw httpError(429, '请稍后重新登录。')
          res.setHeader('WWW-Authenticate', 'Basic realm="QingXia admin", charset="UTF-8"')
          throw httpError(401, '请输入管理员凭据。')
        }
        const before = url.searchParams.get('before')
        const cursor = before === null ? Number.MAX_SAFE_INTEGER : Number(before)
        if (!Number.isSafeInteger(cursor) || cursor <= 0) throw httpError(400, '分页参数有误。')
        res.setHeader('Content-Security-Policy', "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
        send(200, contentTypes['.html'], adminPage(list.all(cursor, pageSize + 1), before))
        return
      }
      if (path === '/download') {
        res.writeHead(302, { Location: download })
        res.end()
        return
      }
      const file = files.get(path) ?? (path.endsWith('/') ? files.get(path.slice(0, -1)) : undefined)
      const served = file ?? files.get('/404.html')
      if (!served) throw httpError(404, '页面不存在。')
      res.setHeader('Cache-Control', path.startsWith('/assets/') && file ? 'public, max-age=31536000, immutable' : 'no-cache')
      if (served.csp) res.setHeader('Content-Security-Policy', served.csp)
      res.writeHead(file ? 200 : 404, { 'Content-Type': served.type, 'Content-Length': served.size })
      if (req.method === 'HEAD') { res.end(); return }
      const stream = createReadStream(served.path)
      res.on('close', () => stream.destroy())
      stream.on('error', () => res.destroy())
      stream.pipe(res)
    } catch (error) {
      req.resume()
      const status = Number.isInteger(error.code) ? error.code : 500
      if (status === 500) console.error('处理请求失败', error.code ?? error.name)
      if (status === 413) res.setHeader('Connection', 'close')
      send(status, contentTypes['.json'], JSON.stringify({ error: status === 500 ? '服务暂时不可用。' : error.message }))
    }
  })
  server.on('close', () => db.close())
  return server
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const port = Number(process.env.PORT ?? 4173)
  const service = createSite({
    origin: process.env.SITE_ORIGIN || `http://127.0.0.1:${port}`,
    dataDir: process.env.DATA_DIR || undefined,
    adminPassword: process.env.ADMIN_PASSWORD,
    downloadOrigin: process.env.DOWNLOAD_ORIGIN || undefined,
    trustLocalProxy: process.env.TRUST_LOCAL_PROXY === '1'
  })
  service.listen(port, '127.0.0.1', () => console.log(`轻匣站点已启动 http://127.0.0.1:${port}`))
  process.once('SIGTERM', () => service.close())
  process.once('SIGINT', () => service.close())
}
