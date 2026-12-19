const fs = require('fs'), path = require('path');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const dataDir = path.join(process.env.APPDATA, 'LumenLaunchpad');
const layoutPath = path.join(dataDir, 'layout.json');
const disk = () => JSON.parse(fs.readFileSync(layoutPath, 'utf8'));
const names = (arr) => arr.map((x) => x.name);
const check = (cond, label, extra) => { if (!cond) { console.log('FAIL  ' + label + (extra !== undefined ? ' :: ' + JSON.stringify(extra) : '')); throw new Error('assert failed: ' + label); } console.log('PASS  ' + label); };
(async () => {
  const list = await (await fetch('http://127.0.0.1:9229/json/list')).json();
  const pg = list.find((x) => x.type === 'page');
  if (!pg) throw new Error('no WebView2 CDP page');
  const ws = new WebSocket(pg.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  let seq = 0; const pending = new Map();
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); m.error ? p.rej(new Error(JSON.stringify(m.error))) : p.res(m.result); } };
  const send = (method, params = {}) => new Promise((res, rej) => { const id = ++seq; pending.set(id, { res, rej }); ws.send(JSON.stringify({ id, method, params })); });
  const ev = async (expression) => { const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }); if (r.exceptionDetails) throw new Error('JS: ' + JSON.stringify(r.exceptionDetails).slice(0, 900)); return r.result.value; };
  const state = async () => JSON.parse(await ev(`JSON.stringify({
    body: document.body.className, opacity: getComputedStyle(document.getElementById('stage')).opacity, surface: document.documentElement.dataset.surface,
    tiles: [...document.querySelectorAll('#track .tile .label')].map(x=>x.textContent),
    folderOpen: !document.getElementById('folderOverlay').hidden,
    folderName: document.getElementById('folderName').textContent,
    folderItems: [...document.querySelectorAll('#folderGrid .tile .label')].map(x=>x.textContent),
    emptyShown: !document.getElementById('folderEmpty').hidden,
    renaming: !document.getElementById('folderNameInput').hidden,
    renameValue: document.getElementById('folderNameInput').value,
    pickerOpen: !document.getElementById('pickerOverlay').hidden,
    pickerTitle: document.getElementById('pickerTitle').textContent,
    pickerMatches: [...document.querySelectorAll('.picker-item .pi-name')].map(x=>x.textContent),
    toast: document.getElementById('toast').hidden ? '' : document.getElementById('toast').textContent
  })`));

  // 0. baseline real Tauri render
  let s = await state();
  check(s.body.includes('visible') && s.opacity === '1', '真实 WebView 收到可见事件并显示 stage', { body: s.body, opacity: s.opacity });
  check(s.surface === 'native', '原生 Acrylic 表面模式已启用', s.surface);
  check(s.tiles.length === 11 && s.tiles[1] === '娱乐' && s.tiles.includes('DeepSeek Harness'), '主页渲染 11 项且图标数据到达', s.tiles);

  // 1. open folder
  await ev(`document.querySelector('#track .tile.folder[aria-label="娱乐"]').click()`); await sleep(450);
  s = await state();
  check(s.folderOpen && s.folderName === '娱乐', '点击文件夹打开面板', { open: s.folderOpen, name: s.folderName });
  const entertainmentBefore = s.folderItems.slice();
  check(entertainmentBefore.length === 14 && entertainmentBefore[0] === 'Oopz' && entertainmentBefore[0] === disk().items[1].items[0].name, '文件夹内容与磁盘一致', { ui: entertainmentBefore.length });

  // 2. picker + search by pinyin initials + Enter adds
  await ev(`document.getElementById('btnAddToFolder').click()`); await sleep(300);
  s = await state();
  check(s.pickerOpen && s.pickerTitle === '添加到「娱乐」' && s.pickerMatches.length > 0, '打开添加到当前文件夹的选择面板', { title: s.pickerTitle, count: s.pickerMatches.length });
  const matchCount = s.pickerMatches.length;
  const qqMatches = JSON.parse(await ev(`(()=>{const i=document.getElementById('pickerInput'); i.value='qq'; i.dispatchEvent(new Event('input',{bubbles:true})); return JSON.stringify([...document.querySelectorAll('.picker-item .pi-name')].slice(0,6).map(x=>x.textContent));})()`));
  check(qqMatches.length > 0 && qqMatches[0] === 'QQ', '选择面板拼音首字母过滤命中 QQ', { matchCount, qqMatches });
  await ev(`document.getElementById('pickerInput').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}))`); await sleep(650);
  s = await state();
  check(!s.pickerOpen && s.folderItems.includes('QQ') && s.folderItems[s.folderItems.length - 1] === 'QQ', 'Enter 把 QQ 加入文件夹并刷新面板', s.folderItems);
  check(disk().items[1].items.some((a) => a.name === 'QQ'), '新增已写入真实 layout.json', names(disk().items[1].items).slice(-3));
  check(!disk().items.some((x) => x.type === 'app' && x.name === 'QQ'), '添加到文件夹未误改主页');

  // 3. rename folder
  await ev(`document.getElementById('folderName').dispatchEvent(new MouseEvent('dblclick',{bubbles:true}))`); await sleep(160);
  s = await state();
  check(s.renaming && s.renameValue === '娱乐', '双击标题进入重命名输入态', { renaming: s.renaming, value: s.renameValue });
  await ev(`(()=>{const i=document.getElementById('folderNameInput'); i.value='娱乐休闲'; i.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true})); return true;})()`); await sleep(650);
  s = await state();
  check(!s.renaming && s.folderName === '娱乐休闲', 'Enter 提交重命名并回到标题', { name: s.folderName, renaming: s.renaming });
  check(disk().items[1].name === '娱乐休闲', '重命名已写入 layout.json', disk().items[1].name);

  // 4. remove QQ via hover × control
  const clicked = await ev(`(()=>{const t=[...document.querySelectorAll('#folderGrid .tile')].find(x=>x.querySelector('.label').textContent==='QQ'); if(!t) return false; t.querySelector('.tile-action').click(); return true;})()`);
  check(clicked, '文件夹内 QQ 磁贴存在 × 移除按钮');
  await sleep(650);
  s = await state();
  check(!s.folderItems.includes('QQ') && s.toast.includes('QQ'), '× 移出文件夹并给出反馈', { count: s.folderItems.length, toast: s.toast });
  check(!disk().items[1].items.some((a) => a.name === 'QQ'), '移除已写入 layout.json');

  // 5. drag reorder inside folder: first item moved after second
  const beforeDrag = s.folderItems.slice();
  const dragClass = await ev(`(()=>{const tiles=[...document.querySelectorAll('#folderGrid .tile')]; const a=tiles[0], b=tiles[1]; const dt=new DataTransfer(); const r=b.getBoundingClientRect(); const x=r.left+r.width*0.8, y=r.top+r.height/2; a.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:dt})); b.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); const cls=b.className; b.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); a.dispatchEvent(new DragEvent('dragend',{bubbles:true,cancelable:true,dataTransfer:dt})); return cls;})()`);
  await sleep(700); s = await state();
  const expectedDrag = beforeDrag.slice(); expectedDrag.splice(0, 1); expectedDrag.splice(1, 0, beforeDrag[0]);
  check(dragClass.includes('drop-after') || dragClass.includes('drop-before') || dragClass.includes('drop-target'), '拖拽过程显示插入指示', dragClass);
  check(JSON.stringify(s.folderItems) === JSON.stringify(expectedDrag), '文件夹内拖拽后次序重排', { first3: s.folderItems.slice(0, 3), was: beforeDrag.slice(0, 3) });
  check(JSON.stringify(names(disk().items[1].items)) === JSON.stringify(expectedDrag), '文件夹重排已持久化', names(disk().items[1].items).slice(0, 3));

  // 6. close folder, drag root app 照片 → folder 工具
  await ev(`document.getElementById('btnCloseFolder').click()`); await sleep(350);
  s = await state(); check(!s.folderOpen, '关闭文件夹面板');
  const dropCls = await ev(`(()=>{const tiles=[...document.querySelectorAll('#track .tile')]; const a=tiles.find(x=>x.querySelector('.label').textContent==='照片'); const b=tiles.find(x=>x.getAttribute('aria-label')==='工具'); const dt=new DataTransfer(); const r=b.getBoundingClientRect(); const x=r.left+r.width/2, y=r.top+r.height/2; a.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:dt})); b.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); const cls=b.className; b.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); a.dispatchEvent(new DragEvent('dragend',{bubbles:true,cancelable:true,dataTransfer:dt})); return cls;})()`);
  await sleep(700); s = await state();
  const d1 = disk();
  check(dropCls.includes('drop-target'), '主页应用拖到文件夹时高亮归入目标', dropCls);
  check(!s.tiles.includes('照片') && !d1.items.some((x) => x.type === 'app' && x.name === '照片'), '照片已从主页移出', s.tiles);
  check(d1.items[2].name === '工具' && d1.items[2].items.some((a) => a.name === '照片'), '照片已归入「工具」并写入磁盘', names(d1.items[2].items).slice(-3));
  console.log('INFO  工具文件夹面板可继续核对');

  // 7. open 工具, drag 照片 out of panel onto overlay → back to root end
  await ev(`document.querySelector('#track .tile.folder[aria-label="工具"]').click()`); await sleep(400);
  s = await state(); check(s.folderOpen && s.folderName === '工具' && s.folderItems.includes('照片'), '打开「工具」确认照片在文件夹内', s.folderItems);
  await ev(`(()=>{const a=[...document.querySelectorAll('#folderGrid .tile')].find(x=>x.querySelector('.label').textContent==='照片'); const ov=document.getElementById('folderOverlay'); const dt=new DataTransfer(); a.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:dt})); ov.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:10,clientY:10})); ov.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:10,clientY:10})); a.dispatchEvent(new DragEvent('dragend',{bubbles:true,cancelable:true,dataTransfer:dt})); return true;})()`);
  await sleep(750); s = await state(); const d2 = disk();
  check(!s.folderItems.includes('照片') && s.folderOpen && s.toast.includes('移回主页'), '拖出面板移回主页并保持文件夹打开', { items: s.folderItems, toast: s.toast });
  check(d2.items[d2.items.length - 1].type === 'app' && d2.items[d2.items.length - 1].name === '照片', '拖出结果写入主页列表末尾', d2.items[d2.items.length - 1].name);
  check(!d2.items[2].items.some((a) => a.name === '照片'), '原文件夹中已无照片');
  await ev(`document.getElementById('btnCloseFolder').click()`); await sleep(350);

  // 8. root reorder Zen before 应用
  const rootBefore = (await state()).tiles;
  const cls2 = await ev(`(()=>{const tiles=[...document.querySelectorAll('#track .tile')]; const a=tiles.find(x=>x.querySelector('.label').textContent==='Zen'); const b=tiles.find(x=>x.querySelector('.label').textContent==='网易云音乐'); const dt=new DataTransfer(); const r=b.getBoundingClientRect(); const x=r.left+6, y=r.top+r.height/2; a.dispatchEvent(new DragEvent('dragstart',{bubbles:true,cancelable:true,dataTransfer:dt})); b.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); const cls=b.className; b.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:dt,clientX:x,clientY:y})); a.dispatchEvent(new DragEvent('dragend',{bubbles:true,cancelable:true,dataTransfer:dt})); return cls;})()`);
  await sleep(750); s = await state(); const d3 = disk();
  check(cls2.includes('drop-before'), '主页拖拽显示 before 插入线', cls2);
  check(s.tiles[4] === 'Zen' && d3.items[4].name === 'Zen', '主页应用重排生效并持久化', { before: rootBefore.slice(0, 6), after: s.tiles.slice(0, 6) });

  // 9. new folder → auto rename input → commit → dissolve back to home
  await ev(`document.getElementById('btnNewFolder').click()`); await sleep(700);
  s = await state(); const dd = disk();
  check(s.folderOpen && s.folderName === '新建文件夹' && s.renaming && s.emptyShown, '新建文件夹后自动打开并聚焦重命名', { name: s.folderName, renaming: s.renaming, empty: s.emptyShown });
  check(dd.items[dd.items.length - 1].type === 'folder' && dd.items[dd.items.length - 1].items.length === 0, '空文件夹已持久化');
  await ev(`(()=>{const i=document.getElementById('folderNameInput'); i.value='临时测试夹'; i.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true})); return true;})()`); await sleep(700);
  s = await state(); check(s.folderName === '临时测试夹' && disk().items.some((x) => x.type === 'folder' && x.name === '临时测试夹'), '新文件夹重命名成功', s.folderName);
  // add an app into the new empty folder via picker
  await ev(`document.getElementById('btnAddToFolder').click()`); await sleep(260);
  await ev(`(()=>{const i=document.getElementById('pickerInput'); i.value='微信'; i.dispatchEvent(new Event('input',{bubbles:true})); return true;})()`); await sleep(160);
  const wxMatches = (await state()).pickerMatches;
  check(wxMatches.includes('微信'), '选择面板中文搜索命中微信', wxMatches.slice(0, 5));
  await ev(`document.getElementById('pickerInput').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}))`); await sleep(700);
  s = await state(); check(s.folderItems.includes('微信') && disk().items.some((x) => x.type === 'folder' && x.name === '临时测试夹' && x.items.some((a) => a.name === '微信')), '向新文件夹添加微信成功', s.folderItems);
  check((await state()).tiles.includes('微信'), '原主页里的微信保留（允许同一应用固定在多处）', (await state()).tiles);
  await ev(`document.getElementById('btnDeleteFolder').click()`); await sleep(800);
  s = await state(); const d4 = disk();
  check(!s.folderOpen && !s.tiles.includes('临时测试夹'), '删除文件夹后关闭面板并从主页移除', s.tiles);
  check(!d4.items.some((x) => x.name === '临时测试夹') && d4.items.filter((x) => x.type === 'app').filter((x) => x.name === '微信').length >= 1, '删除文件夹：内容移回主页并持久化', d4.items.filter((x) => x.type === 'app').map((x) => x.name));
  check(s.toast.includes('1 个应用移回主页'), '删除时提示应用已移回主页', s.toast);

  // 10. search still works with pinyin initials
  await ev(`(()=>{const i=document.getElementById('searchInput'); i.value='wx'; i.dispatchEvent(new Event('input',{bubbles:true})); return true;})()`); await sleep(250);
  const st = await state(); check(st.tiles.includes('微信'), '拼音首字母 wx 搜索真实应用库命中微信', st.tiles);
  await ev(`(()=>{const i=document.getElementById('searchInput'); i.value=''; i.dispatchEvent(new Event('input',{bubbles:true})); return true;})()`); await sleep(200);
  console.log('ALL E2E PASS');
  ws.close();
})().catch((e) => { console.error('E2E ERROR', e.message || e); process.exit(1); });
