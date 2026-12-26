import { createServer } from 'node:http'
import { spawn } from 'node:child_process'
import { readFile, mkdtemp } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { resolve, extname, join } from 'node:path'
import assert from 'node:assert/strict'

const root = resolve(process.argv[2] || 'dist')
const edge = process.env.CHATLINGO_BROWSER || 'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'
const mime = { '.html':'text/html; charset=utf-8', '.js':'text/javascript', '.css':'text/css' }
let resourceRequests = 0
const resultWaiters = new Map()

// Mock only native IPC. The page runs the real built Vue app in an isolated browser.
function setup() {
  const callbacks = new Map(), listeners = new Map()
  let id = 0
  window.testIPC = { calls: [], emit(event, payload) {
    for (const handler of listeners.get(event) || []) callbacks.get(handler)?.({ event, payload })
  }}
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: {label: 'test'}, currentWebview: {windowLabel:'test',label:'test'} },
    transformCallback(handler) { callbacks.set(++id, handler); return id },
    unregisterCallback(handler) { callbacks.delete(handler) },
    async invoke(cmd,args) {
      window.testIPC.calls.push([cmd,args])
      if (cmd === 'plugin:event|listen') {
        const found = listeners.get(args.event) || []
        found.push(args.handler); listeners.set(args.event, found)
        return args.handler
      }
      if (cmd === 'get_config') return {quickbar:{targetLangs:['en','ja'],defaultTarget:'en'},outputTarget:'zh-CN'}
      return null
    },
  }
}
async function run() {
  const wait = (n=50) => new Promise(r=>setTimeout(r,n))
  const check = (ok,msg) => { if(!ok) throw Error(msg) }
  const seen = cmd => window.testIPC.calls.find(([name])=>name===cmd)
  const last = cmd => window.testIPC.calls.filter(([name])=>name===cmd).at(-1)
  const emit = window.testIPC.emit
  const setText = (el,text) => { el.value=text; el.dispatchEvent(new Event('input',{bubbles:true})) }
  try {
    const quick = location.pathname.includes('quickbar')
    const ready = quick ? 'get_config' : 'panel_ready'
    for(let i=0;i<60 && !seen(ready);i++) await wait()
    check(seen(ready), 'native mock not ready')
    await wait()
    if (quick) {
      const source = document.querySelector('textarea'), target = document.querySelector('select')
      check(document.querySelector('.quickbar-hint'), 'idle courtsey hint missing')
      setText(source,'Synthetic prompt 1'); await wait()
      document.querySelector('.submit').click(); await wait()
      const first = last('submit_input')[1].id
      check(source.readOnly && target.disabled, 'active request must lock input and target')
      check(document.querySelector('.cancel'), 'cancel control absent')
      emit('quickbar-chunk',{id:first,text:'Partial old'}); await wait()
      document.querySelector('.cancel').click(); await wait()
      check(last('cancel_quickbar')[1].id===first,'cancel requested for wrong id')
      check(!source.readOnly && !target.disabled && source.value==='Synthetic prompt 1','cancel must preserve editable source')
      emit('quickbar-chunk',{id:first,text:'Stale response'})
      emit('quickbar-done',{id:first,ok:true,pasted:true})
      emit('glossary-warn',{id:first,engine:'',text:'Stale glossary warning'})
      await wait()
      check(!document.body.innerText.includes('Stale response')&&!document.body.innerText.includes('Stale glossary warning'),'stale response leaked after cancel')
      setText(source,'Synthetic prompt 2');await wait()
      document.querySelector('.submit').click(); await wait()
      const second=last('submit_input')[1].id
      check(second!==first,'request id reused')
      emit('quickbar-chunk',{id:second,text:'Translated 2'})
      emit('quickbar-done',{id:second,ok:true,pasted:false});await wait()
      check(document.querySelector('.output-text').innerText==='Translated 2','final response not displayed')
      check(document.querySelector('.result-actions').children.length===2,'manual paste should be present for fresh result')
      setText(source,'Edited');await wait()
      check(document.querySelector('.result-actions').children.length===1,'stale result remains pasteable')
      check(document.querySelector('.feedback.warning'),'stale warning absent')
      document.querySelector('.submit').click(); await wait()
      const third=last('submit_input')[1].id
      emit('quickbar-multi-start',{id:third,engines:['llm','deepl','aliyun']});
      emit('quickbar-chunk',{id:third,engine:'llm',text:'First comparison'});
      emit('quickbar-chunk',{id:third,engine:'deepl',text:'Second comparison'});
      emit('quickbar-engine-error',{id:third,engine:'aliyun',error:'Synthetic unavailable provider'});
      emit('quickbar-done',{id:third,ok:true,pasted:false});await wait()
      check(document.querySelectorAll('.result').length===3 && document.querySelector('.compare-hint'),'comparison cards missing')
      document.querySelectorAll('.result')[1].querySelector('.result-actions button:last-child').click();await wait()
      check(last('paste_text')[1].text==='Second comparison','selected engine paste did not use its text')
      const failed=document.querySelectorAll('.result')[2]
      check(failed.querySelector('.feedback.error').textContent==='Synthetic unavailable provider','per-engine failure missing')
      check(failed.querySelector('.result-actions button:last-child').disabled,'failed engine can be pasted')
    } else {
      emit('panel-start',{original:'Synthetic original',outputTarget:'zh-CN',compare:false})
      emit('panel-chunk',{text:'**Strong** text <img src="/beacon.png"><video src="/media.mp4"></video><svg></svg>'})
      emit('panel-done',{ok:true})
      for(let i=0;i<60&&!document.querySelector('.translation strong');i++)await wait()
      check(document.querySelector('.translation strong')?.textContent==='Strong','Markdown rendering did not complete')
      check(!document.querySelector('.translation img,.translation video,.translation svg'),'remote media or active element remains')
    }
    document.documentElement.dataset.smoke='passed'
  } catch(error) { document.documentElement.dataset.smoke='failed'; document.documentElement.dataset.error=String(error) }
  await fetch('/test-result'+location.pathname,{method:'POST',body:JSON.stringify({status:document.documentElement.dataset.smoke,error:document.documentElement.dataset.error})})
}
const server=createServer(async(req,res)=>{
  const pathname=new URL(req.url,'http://localhost').pathname
  if (pathname.startsWith('/test-result/')) {
    let body=''; for await(const chunk of req)body+=chunk;
    resultWaiters.get(pathname.slice('/test-result/'.length).replace('.html',''))?.(JSON.parse(body));
    res.writeHead(200).end('ok');return;
  }
  if (pathname==='/beacon.png'||pathname==='/media.mp4') {resourceRequests++;res.writeHead(204).end();return}
  const file=resolve(root,'.'+pathname)
  if(!file.startsWith(root+'\\')&&!file.startsWith(root+'/')){res.writeHead(403).end();return}
  try {
    let data=await readFile(file)
    if(extname(file)==='.html'){
      data=data.toString('utf8').replace('</head>', '<script>('+setup.toString()+')();</script></head>')
        .replace('</body>','<script>('+run.toString()+')();</script></body>')
    }
    res.writeHead(200,{'Content-Type':mime[extname(file)]||'application/octet-stream'}).end(data)
  } catch {res.writeHead(404).end()}
})
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve))
const origin='http://127.0.0.1:'+server.address().port
async function smoke(page) {
  const profile=await mkdtemp(join(tmpdir(),'chatlingo-ui-smoke-'))
  const result=new Promise((resolve,reject)=>{resultWaiters.set(page,resolve);setTimeout(()=>reject(Error(page+' did not report a test result')),20000).unref()})
  const child=spawn(edge,['--headless=new','--disable-gpu','--no-first-run','--disable-background-networking','--disable-component-update','--no-default-browser-check','--window-size=520,325','--virtual-time-budget=10000','--user-data-dir='+profile,'--dump-dom',origin+'/'+page+'.html'],{windowsHide:true,stdio:['ignore','pipe','pipe']})
  let output='',errors=''
  child.stdout.on('data',data=>output+=data)
  child.stderr.on('data',data=>errors+=data)
  const timer=setTimeout(()=>child.kill(),45000)
  try {
    child.on('error',error=>resultWaiters.get(page)?.({status:'failed',error:String(error)}))
    const actual=await result
    assert.equal(actual.status,'passed',page+' script result '+actual.error+errors.slice(-300))
    console.log(page+': passed')
  } finally {clearTimeout(timer);child.kill();resultWaiters.delete(page)}
}
try {
  await smoke('quickbar')
  await smoke('panel')
  assert.equal(resourceRequests,0,'Markdown tried to fetch a remote resource')
  console.log('All browser smoke checks passed; no remote assets requested.')
} finally {server.close()}
