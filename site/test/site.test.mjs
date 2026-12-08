import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { once } from 'node:events'
import { createSite } from '../server.mjs'

const temporary = mkdtempSync(join(tmpdir(), 'qingxia-site-'))
const dist = join(temporary, 'public')
const origin = 'https://qingxia.example'
const password = 'unit-test-secret-unique'
const auth = { Authorization: 'Basic ' + Buffer.from('admin:' + password).toString('base64') }
let server, address

before(() => {
  mkdirSync(dist)
  writeFileSync(join(dist, 'index.html'), '<html><script>window.ready=true</script></html>')
  writeFileSync(join(dist, 'feedback.html'), '<html>意见</html>')
  writeFileSync(join(dist, '404.html'), '找不到')
})
after(async () => {
  await close()
  rmSync(temporary, { recursive: true, force: true })
})

async function close() {
  if (server?.listening) await new Promise(resolve => server.close(resolve))
}
async function open(options = {}) {
  await close()
  server = createSite({ origin, dist, dataDir: join(temporary, 'private'), adminPassword: password, ...options })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  address = 'http://127.0.0.1:' + server.address().port
}
function post(data, headers = {}) {
  return fetch(address + '/api/feedback', {
    method: 'POST', headers: { Origin: origin, 'Content-Type': 'application/json', ...headers },
    body: typeof data === 'string' ? data : JSON.stringify(data)
  })
}

test('静态链接、下载目标、CSP 和私有数据隔离', async () => {
  await open()
  const home = await fetch(address)
  assert.equal(home.status, 200)
  const csp = home.headers.get('content-security-policy')
  assert.match(csp, /(?:^|; )script-src 'self' https:\/\/analytics\.msfpswlai\.cn\/script\.js 'sha256-[^']+'(?:;|$)/)
  assert.match(csp, /(?:^|; )connect-src 'self' https:\/\/analytics\.msfpswlai\.cn(?:;|$)/)
  for (const path of ['/feedback', '/feedback.html', '/feedback/'])
    assert.equal((await fetch(address + path)).status, 200)
  for (const path of ['/data/feedback.sqlite', '/server.mjs', '/missing'])
    assert.equal((await fetch(address + path)).status, 404)
  const release = await fetch(address + '/download', { redirect: 'manual' })
  assert.equal(release.status, 302)
  assert.equal(release.headers.get('location'), 'https://downloads.msfpswlai.cn/qingxia/latest/QingXia.exe')
  assert.equal(release.headers.get('cache-control'), 'no-store')
})

test('下载源可配置但仅接受无路径和凭据的 HTTPS 源地址', async () => {
  await open({ downloadOrigin: 'https://downloads.example' })
  const release = await fetch(address + '/download', { redirect: 'manual' })
  assert.equal(release.headers.get('location'), 'https://downloads.example/qingxia/latest/QingXia.exe')
  for (const downloadOrigin of [
    'http://downloads.example', 'https://user:pass@downloads.example',
    'https://downloads.example/', 'https://downloads.example/path',
    'https://downloads.example?file=other', 'https://downloads.example#fragment',
    ' https://downloads.example', 'not-a-url'
  ]) {
    assert.throws(() => createSite({ origin, dist, downloadOrigin, dataDir: join(temporary, 'invalid') }))
  }
})

test('同源提交、持久化、后台鉴权及安全呈现', async () => {
  await open()
  const data = { title: '<script>alert(1)</script>', details: '计算文件哈希 & 比较结果' }
  const saved = await post(data)
  assert.equal(saved.status, 201)
  assert.equal((await saved.json()).id, 1)
  await open()
  const unauthorized = await fetch(address + '/admin')
  assert.equal(unauthorized.status, 401)
  assert.match(unauthorized.headers.get('www-authenticate'), /Basic/)
  assert.equal((await fetch(address + '/admin?before=bad', { headers: auth })).status, 400)
  const page = await fetch(address + '/admin', { headers: auth })
  assert.equal(page.headers.get('cache-control'), 'no-store')
  const html = await page.text()
  assert.match(html, /&lt;script&gt;/)
  assert.match(html, /计算文件哈希 &amp; 比较结果/)
  assert.doesNotMatch(html, /<script>/)
  assert.doesNotMatch(await (await fetch(address + '/admin?before=1', { headers: auth })).text(), /alert\(1\)/)
  await open({ adminPassword: '' })
  assert.equal((await fetch(address + '/admin', { headers: auth })).status, 503)
})

test('拒绝跨源、超限、未知格式，按来源限流', async () => {
  await open()
  const data = { title: 'JSON', details: '用例' }
  for (const [body, headers, code] of [
    [data, { Origin: 'https://external.example' }, 403],
    [data, { 'Content-Type': 'text/plain' }, 415], ['[', {}, 400],
    [null, {}, 422], [{ ...data, title: '  ' }, {}, 422],
    [{ ...data, details: 'x'.repeat(2001) }, {}, 422], ['x'.repeat(17_000), {}, 413]
  ]) assert.equal((await post(body, headers)).status, code)
  for (let i = 0; i < 5; i++) assert.equal((await post(data)).status, 201)
  assert.equal((await post(data, { 'X-Real-IP': 'changed' })).status, 429)
})

test('连续错误凭据触发登录限流', async () => {
  await open()
  for (let i = 0; i < 8; i++) assert.equal((await fetch(address + '/admin', { headers: { Authorization: 'Basic wrong' } })).status, 401)
  assert.equal((await fetch(address + '/admin', { headers: auth })).status, 429)
})
