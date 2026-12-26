import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { access, copyFile, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

// The disposable GitHub runner can also test official artifacts.
const expectedIdentifier = process.env.GITHUB_ACTIONS === 'true' ? 'com.remsy.chatlingo' : 'com.remsy.chatlingo.ocrreview'
const binary = process.argv[2]
const installed = process.argv.includes('--installed')
const legacy = process.argv.includes('--expect-v140-gate')
const prepareUpgrade = process.argv.includes('--prepare-upgrade')
const reuseProfile = process.argv.includes('--reuse-upgrade-profile')
assert.ok(!(prepareUpgrade || reuseProfile) || installed, 'Upgrade testing requires an installed application')
if (installed) {
  assert.equal(process.env.GITHUB_ACTIONS, 'true')
  assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted', 'Only test the installed app on a disposable runner')
}
assert.ok(binary, 'Pass the review chatlingo.exe path')

let providerRequests = 0
const provider = createServer((request, response) => {
  providerRequests++
  request.resume()
  if (providerRequests === 1) {
    response.writeHead(503).end('Synthetic temporary failure')
    return
  }
  response.writeHead(200, { 'Content-Type': 'application/json' })
    .end(JSON.stringify({ choices: [{ message: { content: 'Synthetic OCR response' } }] }))
})

async function listen(server, port = 0) {
  server.listen(port, '127.0.0.1')
  await once(server, 'listening')
  return server.address().port
}

async function findPage(port, app, page) {
  const startupDeadline = Date.now() + 60000
  while (Date.now() < startupDeadline) {
    if (app.exitCode !== null) throw Error('Review process exited with code ' + app.exitCode)
    const targets = await fetch('http://127.0.0.1:' + port + '/json/list', { signal: AbortSignal.timeout(500) })
      .then(result => result.json())
      .catch(() => [])
    const view = targets.find(target => target.url?.endsWith(page))
    if (view) return view.webSocketDebuggerUrl
    await delay(250)
  }
  throw Error('Review WebView was unavailable: ' + page)
}

function createEvaluator(socket) {
  let id = 0
  const requests = new Map()
  socket.addEventListener('message', ({ data }) => {
    const response = JSON.parse(data)
    requests.get(response.id)?.(response)
  })
  return async function evaluate(expression) {
    const command = ++id
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        requests.delete(command)
        reject(Error('Waiting for the review WebView timed out'))
      }, 8000)
      requests.set(command, response => {
        clearTimeout(timer)
        requests.delete(command)
        const { result, exceptionDetails } = response.result ?? {}
        if (response.error || exceptionDetails) {
          reject(Error(exceptionDetails?.exception?.description ?? exceptionDetails?.exception?.value ??
            response.error?.message ?? exceptionDetails.text))
        } else {
          resolve(result.value)
        }
      })
      socket.send(JSON.stringify({
        id: command, method: 'Runtime.evaluate',
        params: { expression, awaitPromise: true, returnByValue: true },
      }))
    })
  }
}

async function smoke() {
  const portProbe = createServer()
  const debugPort = await listen(portProbe)
  portProbe.close()

  const profile = await mkdtemp(join(resolve(process.env.RUNNER_TEMP || process.env.TEMP), 'chatlingo-ocr-smoke-'))
  const exe = installed ? resolve(binary) : join(profile, 'chatlingo.exe')
  const configDir = installed ? join(process.env.APPDATA, expectedIdentifier) : join(profile, 'data')
  if (!installed) {
    await copyFile(resolve(binary), exe)
    await writeFile(join(profile, 'chatlingo.portable'), '')
  }
  await mkdir(configDir, { recursive: true })
  const configFile = join(configDir, 'config.json')
  let providerPort
  if (reuseProfile) {
    const fixture = JSON.parse(await readFile(configFile, 'utf8'))
    assert.equal(fixture.engine.apiKey, 'synthetic-key', 'Expected the disposable upgrade profile')
    const previousProvider = new URL(fixture.engine.baseUrl)
    assert.equal(previousProvider.hostname, '127.0.0.1')
    providerPort = await listen(provider, Number(previousProvider.port))
  } else {
    providerPort = await listen(provider)
    await writeFile(configFile, JSON.stringify({
      engine: { apiKey: 'synthetic-key', baseUrl: 'http://127.0.0.1:' + providerPort + '/v1' },
      clipboard: { monitor: false, visionModel: 'synthetic-vision', ocrLanguage: 'en-US' },
      quickbar: { hotkey: 'alt+shift+f9', autoCopy: false, autoPaste: false },
    }), { flag: 'wx' })
  }
  const app = spawn(exe, [], {
    cwd: profile, windowsHide: true, stdio: 'ignore',
    env: {
      ...process.env,
      HTTP_PROXY: 'http://127.0.0.1:1', HTTPS_PROXY: 'http://127.0.0.1:1', NO_PROXY: '127.0.0.1,localhost',
      WEBVIEW2_USER_DATA_FOLDER: join(profile, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-address=127.0.0.1 --remote-debugging-port=' + debugPort,
    },
  })
  let socket, snip, screenFixture
  try {
    socket = new WebSocket(await findPage(debugPort, app, '/quickbar.html'))
    await once(socket, 'open', { signal: AbortSignal.timeout(6000) })
    const evaluate = createEvaluator(socket)
    const invoke = (name, args = {}) => evaluate(
      'window.__TAURI_INTERNALS__.invoke(' + JSON.stringify(name) + ', ' + JSON.stringify(args) + ')',
    )
    for (let attempt = 0; attempt < 40; attempt++) {
      if (await evaluate("Boolean(window.__TAURI_INTERNALS__?.invoke && document.querySelector('textarea'))")) break
      await delay(100)
    }
    assert.equal(await invoke('plugin:app|identifier'), expectedIdentifier)

    const png = await evaluate("(" + (() => {
      const canvas = document.createElement('canvas')
      canvas.width = 620
      canvas.height = 100
      const context = canvas.getContext('2d')
      context.fillStyle = '#fff'
      context.fillRect(0, 0, 620, 100)
      context.fillStyle = '#000'
      context.font = '35px Segoe UI'
      context.fillText('SYNTHETIC OCR TEST', 20, 60)
      return canvas.toDataURL('image/png')
    }).toString() + ")()")
    const config = await invoke('get_config')
    assert.equal(config.clipboard.ocrMode, 'local', 'Legacy vision settings should migrate to local')
    assert.equal(config.clipboard.visionModel, 'synthetic-vision')
    assert.equal(config.clipboard.monitor, false)
    assert.equal(config.quickbar.hotkey, 'alt+shift+f9')
    const version = await invoke('plugin:app|version')
    if (legacy) assert.equal(version, '1.4.0')
    if (legacy || (prepareUpgrade && version === '1.4.0')) {
      await assert.rejects(invoke('request_screenshot'), /MSIX/)
      await assert.rejects(invoke('list_ocr_languages'), /MSIX/)
      await assert.rejects(invoke('submit_screenshot', { image: png, ocrMode: 'local' }), /MSIX/)
      assert.equal(providerRequests, 0)
      console.log('Reproduced the v1.4.0 NSIS OCR prompt before capture for ' + exe)
      return
    }
    if (prepareUpgrade) {
      console.log('Prepared the disposable upgrade profile for v' + version)
      return
    }

    const languages = await invoke('list_ocr_languages')
    assert.equal(languages.backend, 'bundled')
    for (const tag of ['en-US', 'zh-Hans', 'zh-Hant', 'ja-JP', 'ko-KR']) {
      assert.ok(languages.installed.some(language => language.tag === tag), 'Missing bundled language ' + tag)
    }
    config.clipboard.ocrLanguage = 'fr-FR'
    await invoke('save_config', { config })
    await assert.rejects(invoke('request_screenshot'), /不支持/)
    await assert.rejects(invoke('submit_screenshot', { image: png, ocrMode: 'local' }), /不支持/)
    config.clipboard.ocrLanguage = 'en-GB'
    await invoke('save_config', { config })

    if (installed) {
      const readyFile = join(profile, 'synthetic-screen-ready')
      screenFixture = spawn('powershell.exe', [
        '-NoProfile', '-File', resolve('scripts', 'ocr-synthetic-screen.ps1'), readyFile,
      ], { windowsHide: true, stdio: 'ignore' })
      for (let attempt = 0; attempt < 50; attempt++) {
        if (screenFixture.exitCode !== null) throw Error('Synthetic screen fixture exited')
        if (await access(readyFile).then(() => true, () => false)) break
        await delay(200)
      }
      await access(readyFile)
      await invoke('request_screenshot')
      snip = new WebSocket(await findPage(debugPort, app, '/snip.html'))
      await once(snip, 'open', { signal: AbortSignal.timeout(6000) })
      const evaluateSnip = createEvaluator(snip)
      let ready = false
      for (let attempt = 0; attempt < 40; attempt++) {
        ready = await evaluateSnip('Array.from(document.images).some(image => image.complete && image.naturalWidth > 0)')
        if (ready) break
        await delay(100)
      }
      assert.ok(ready, 'The synthetic screen did not reach the screenshot overlay')
      const cancelled = await evaluateSnip(`(() => {
        const button = document.querySelector('[aria-label="取消截图"]')
        if (!button) return false
        button.click()
        return true
      })()`)
      assert.ok(cancelled, 'The screenshot cancel button was missing')
      await delay(150)
      assert.equal(await evaluateSnip('document.images.length'), 0, 'Cancelling should clear the capture')
      assert.equal(providerRequests, 0)
      console.log('Installed app captured the synthetic screen and cancelled selection without contacting a provider')
      snip.close()
      screenFixture.kill()
    }

    await assert.rejects(invoke('submit_screenshot', {
      image: 'data:image/png;base64,aGVsbG8=', ocrMode: 'local',
    }), /PNG/)
    await invoke('submit_screenshot', { image: png, ocrMode: 'local' })
    for (let attempt = 0; attempt < 40; attempt++) {
      if (await evaluate("document.querySelector('textarea').value")) break
      await delay(100)
    }
    const recognized = await evaluate("document.querySelector('textarea').value")
    assert.match(recognized.replace(/[^A-Z]/gi, '').toUpperCase(), /SYNTHETICOCRTEST/)
    assert.equal(providerRequests, 0, 'Local recognition must never contact a provider')

    config.clipboard.ocrMode = 'cloud'
    await invoke('save_config', { config })
    await assert.rejects(invoke('submit_screenshot', { image: png, ocrMode: 'local' }), /模式已变更/)
    await assert.rejects(invoke('submit_screenshot', { image: png, ocrMode: 'cloud' }), /确认发送/)
    await assert.rejects(invoke('submit_screenshot', {
      image: 'data:image/png;base64,aGVsbG8=', ocrMode: 'cloud', cloudConfirmed: true,
    }), /PNG/)
    assert.equal(providerRequests, 0, 'OCR contacted the provider without a valid confirmed crop')

    const confirmed = { image: png, ocrMode: 'cloud', cloudConfirmed: true }
    await assert.rejects(invoke('submit_screenshot', confirmed), /503/)
    await invoke('submit_screenshot', confirmed)
    for (let attempt = 0; attempt < 30; attempt++) {
      if (await evaluate("document.querySelector('textarea').value") === 'Synthetic OCR response') break
      await delay(100)
    }
    assert.equal(await evaluate("document.querySelector('textarea').value"), 'Synthetic OCR response')
    assert.equal(providerRequests, 2, 'Each confirmed submission should send one request')
    console.log('Bundled OCR, consent, missing-language recovery and loopback retry passed for ' + exe)
  } finally {
    if (snip?.readyState === WebSocket.OPEN) snip.close()
    if (screenFixture?.exitCode === null) screenFixture.kill()
    socket?.close()
    if (app.exitCode === null) {
      app.kill()
      await once(app, 'exit')
    }
    provider.closeAllConnections()
  }
}

try {
  await smoke()
} finally {
  provider.close()
}
