const fs = require('fs'), path = require('path');
(async () => {
  const port = Number(process.argv[2] || 9229);
  const expr = process.argv[3] || `JSON.stringify({ready:document.readyState,tauri:typeof window.__TAURI__,tauriKeys:window.__TAURI__?Object.keys(window.__TAURI__):[],core:window.__TAURI__&&window.__TAURI__.core?Object.keys(window.__TAURI__.core):[],lumen:typeof window.lumen,lumenKeys:window.lumen?Object.keys(window.lumen):[],body:document.body.className,html:document.documentElement.className,surface:document.documentElement.dataset.surface,stageOpacity:getComputedStyle(document.getElementById('stage')).opacity,tiles:document.querySelectorAll('.tile').length,labels:[...document.querySelectorAll('.tile .label')].map(x=>x.textContent).slice(0,15),scripts:[...document.scripts].map(s=>s.src),title:document.title})`;
  const list = await (await fetch('http://127.0.0.1:'+port+'/json/list')).json();
  const pg = list.find(x => x.type === 'page');
  if (!pg) throw new Error('no page target');
  const ws = new WebSocket(pg.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  let seq = 0; const pending = new Map();
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); m.error ? p.rej(new Error(JSON.stringify(m.error))) : p.res(m.result); } };
  const send = (method, params = {}) => new Promise((res, rej) => { const id = ++seq; pending.set(id, { res, rej }); ws.send(JSON.stringify({ id, method, params })); });
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) console.log('EXCEPTION', JSON.stringify(r.exceptionDetails).slice(0, 1500));
  else console.log(typeof r.result.value === 'string' ? r.result.value : JSON.stringify(r.result.value));
  if (process.argv[4]) { const shot = await send('Page.captureScreenshot', { format: 'png' }); fs.writeFileSync(process.argv[4], Buffer.from(shot.data, 'base64')); console.log('shot saved ' + process.argv[4]); }
  ws.close();
})().catch(e => { console.error('ERR', e.stack || e); process.exit(1); });
