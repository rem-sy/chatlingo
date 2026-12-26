import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { copyFile, mkdir, mkdtemp, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

// The disposable GitHub runner can also test official artifacts.
const expectedIdentifier = process.env.GITHUB_ACTIONS === 'true' ? 'com.remsy.chatlingo' : 'com.remsy.chatlingo.ocrreview'
const binary = process.argv[2]
const startupOnly = process.argv.includes('--startup-only')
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

async function listen(server) {
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return server.address().port
}

async function findQuickbar(port, app) {
  const startupDeadline = Date.now() + (process.env.GITHUB_ACTIONS === 'true' ? 60000 : 15000)
  let targetUrls = []
  let endpointResponded = false
  while (Date.now() < startupDeadline) {
    if (app.exitCode !== null) throw Error('Review process exited with code ' + app.exitCode)
    const targets = await fetch('http://127.0.0.1:' + port + '/json/list', { signal: AbortSignal.timeout(500) })
      .then(result => result.json())
      .then(result => {
        endpointResponded = true
        return Array.isArray(result) ? result : []
      })
      .catch(() => [])
    const view = targets.find(target => target.url?.endsWith('/quickbar.html'))
    if (view) return view.webSocketDebuggerUrl
    if (targets.length) targetUrls = targets.map(({ url }) => url)
    await delay(250)
  }
  const detail = endpointResponded ? JSON.stringify(targetUrls) : 'debug endpoint unresponsive'
  throw Error('Review Quickbar was unavailable: ' + detail)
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
  const providerPort = await listen(provider)
  const portProbe = createServer()
  const debugPort = await listen(portProbe)
  portProbe.close()

  const profile = await mkdtemp(join(resolve(process.env.RUNNER_TEMP || process.env.TEMP), 'chatlingo-ocr-smoke-'))
  const exe = join(profile, 'chatlingo.exe')
  await copyFile(resolve(binary), exe)
  await writeFile(join(profile, 'chatlingo.portable'), '')
  await mkdir(join(profile, 'data'))
  await writeFile(join(profile, 'data', 'config.json'), JSON.stringify({
    engine: { apiKey: 'synthetic-key', baseUrl: 'http://127.0.0.1:' + providerPort + '/v1' },
    clipboard: { monitor: false, visionModel: 'synthetic-vision', ocrLanguage: 'en-US' },
    quickbar: { hotkey: 'alt+shift+f9', autoCopy: false, autoPaste: false },
  }))
  const app = spawn(exe, [], {
    cwd: profile, windowsHide: true, stdio: ['ignore', 'ignore', 'pipe'],
    env: {
      ...process.env,
      HTTP_PROXY: 'http://127.0.0.1:1', HTTPS_PROXY: 'http://127.0.0.1:1', NO_PROXY: '127.0.0.1,localhost',
      WEBVIEW2_USER_DATA_FOLDER: join(profile, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-address=127.0.0.1 --remote-debugging-port=' + debugPort,
    },
  })
  let startupLog = ''
  app.stderr.setEncoding('utf8')
  app.stderr.on('data', chunk => { startupLog = (startupLog + chunk).slice(-4000) })
  let socket
  try {
    socket = new WebSocket(await findQuickbar(debugPort, app))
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
    if (startupOnly) {
      assert.equal(await evaluate("Boolean(document.querySelector('textarea'))"), true)
      console.log('Native Quickbar startup passed for ' + binary)
      return
    }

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
    await assert.rejects(invoke('list_ocr_languages'), /MSIX/)
    for (let attempt = 0; attempt < 2; attempt++) {
      await assert.rejects(invoke('submit_screenshot', { image: png, ocrMode: 'local' }), /MSIX/)
    }
    assert.equal(providerRequests, 0, 'Local failures made a provider request')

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
    console.log('Native OCR gate, consent, image validation and loopback retry passed for ' + resolve(binary))
  } catch (error) {
    if (startupLog) console.error(startupLog)
    if (startupOnly && process.env.GITHUB_ACTIONS === 'true') {
      const inspect = [
        "$children = Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\"",
        '$children | ForEach-Object {',
        '  [pscustomobject]@{',
        '    Id=$_.ProcessId; Parent=$_.ParentProcessId;',
        "    UsesDebugPort=$_.CommandLine -match 'remote-debugging-port';",
        "    UsesProfile=$_.CommandLine -match 'chatlingo-ocr-smoke';",
        '    Listening=(@(Get-NetTCPConnection -State Listen -OwningProcess $_.ProcessId -ErrorAction SilentlyContinue).Count)',
        '  }',
        '} | ConvertTo-Json -Compress',
      ].join('\n')
      console.error('Expected debug port:', debugPort, 'app PID:', app.pid)
      try {
        console.error(execFileSync('pwsh.exe', ['-NoProfile', '-Command', inspect], { encoding: 'utf8', timeout: 20000 }))
      } catch {
        console.error('Could not inspect the runner WebView processes.')
      }
    }
    throw error
  } finally {
    socket?.close()
    if (app.exitCode === null) app.kill()
    provider.closeAllConnections()
  }
}

try {
  await smoke()
} finally {
  provider.close()
}
