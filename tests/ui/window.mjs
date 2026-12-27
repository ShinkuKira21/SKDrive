// Drives the real SKDrive window on a hidden display, against a real rclone mount of throwaway
// local folders. Nothing goes to the internet and no real drive is touched.
//   cargo build -p skdrive --bins --examples && cargo build -p skdrive-engine --example link && node tests/ui/window.mjs [SCREENSHOT_FOLDER]
// PART=storage checks the storage choices instead, and PART=google a drive whose own list is out of date,
// PART=shared Shared with me, which is only read, and PART=refused having only a drive that SKDrive can't use.
// The parts can run side by side.
// Needs rclone, FUSE, weston and WebKitWebDriver, and 21 GB free where temporary files go.
import { spawn, execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync, statSync, copyFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import assert from 'node:assert/strict';

// Set BACKGROUND to the real background program to test against that instead of the stand-in.
const shots = process.argv[2], port = 4400 + process.pid % 500, repo = resolve(import.meta.dirname, '../..'), box = mkdtempSync(join(tmpdir(), 'skd-'));
const at = (...p) => join(box, ...p), sleep = ms => new Promise(r => setTimeout(r, ms));
const running = [], part = process.env.PART || 'window';
const units = at('home/.config/systemd/user');
for (const d of ['run', 'remote', 'Demo Drive', 'cache', 'bin', 'state', 'run/gdrive-demo', units.slice(box.length + 1)]) mkdirSync(at(d), { recursive: true, mode: 0o700 });
const env = { ...process.env, HOME: at('home'), XDG_RUNTIME_DIR: at('run'), WAYLAND_DISPLAY: 'skd', GDK_BACKEND: 'wayland', TAURI_WEBVIEW_AUTOMATION: 'true', GTK_A11Y: 'none', NO_AT_BRIDGE: '1', LIBGL_ALWAYS_SOFTWARE: '1', WEBKIT_DISABLE_DMABUF_RENDERER: '1', PATH: `${at('bin')}:${process.env.PATH}` };
for (const k of ['DISPLAY', 'DBUS_SESSION_BUS_ADDRESS', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_CACHE_HOME', 'XDG_STATE_HOME']) delete env[k];
const start = (cmd, args, more) => { const p = spawn(cmd, args, { env: { ...env, ...more }, stdio: ['ignore', 'ignore', 'pipe'] }); p.log = ''; p.stderr.on('data', d => p.log += d); p.on('error', e => p.log += e); running.push(p); return p; };
const until = async (what, f, ms = 15000) => { const end = Date.now() + ms; let last; while (Date.now() < end) { try { if (last = await f()) return last; } catch (e) { last = e; } await sleep(100); } throw new Error(`gave up waiting: ${what} (${last})`); };

// The sample drive. `other` has a service but isn't mounted.
const put = (path, bytes) => { mkdirSync(at('remote', path, '..'), { recursive: true }); writeFileSync(at('remote', path), Buffer.alloc(bytes, 7)); };
put('Documents/Notes.txt', 900); put('Documents/Letter & <b>bold.odt', 40e3); put('Pictures/Holiday/beach.jpg', 2e6);
put('Report 2.pdf', 1.8e6); put('Report 10.pdf', 9e5); put('Budget.ods', 2e5); put('Film.mp4', 16e6); mkdirSync(at('remote/Empty folder'));
mkdirSync(at('remote/Large folder')); for (let i = 1; i <= 10000; i++) writeFileSync(at('remote/Large folder', `Photo ${String(i).padStart(5, '0')}.jpg`), '');
writeFileSync(at('conf'), '[t]\ntype = local\n');
const mount = `"${at('Demo Drive')}" --cache-dir ${at('cache')} --vfs-cache-mode full --config ${at('conf')}`;
// Stands in for losing the internet: asking Google fails while a file called `offline` is there.
writeFileSync(at('bin/rclone'), `#!/bin/sh\necho "$*" >> ${at('asked')}\n[ -e ${at('offline')} ] && { echo 'no such host' >&2; exit 1; }\n[ -e ${at('slow')} ] && sleep 2\nexec /usr/bin/rclone "$@"\n`, { mode: 0o755 });
writeFileSync(join(units, 'gdrive-demo.service'), `[Service]\nExecStart=${part === 'google' ? at('bin/rclone') : '/usr/bin/rclone'} mount t:${at('remote')} ${mount}${part === 'google' ? ' --exclude /Hidden/**' : part === 'shared' ? ' --drive-shared-with-me --read-only' : ''}\n`);
// rclone names the records of Shared with me differently, which a local folder can't show. The test's own mount can be
// written to, so that every refusal is SKDrive's.
if (part === 'shared') mkdirSync(join(at('cache/vfsMeta/t{ysOIc}'), at('remote')), { recursive: true });
writeFileSync(join(units, 'gdrive-other.service'), `[Service]\nExecStart=/usr/bin/rclone mount t:${at('remote')} ${at('nowhere')} --cache-dir ${at('cache2')} --vfs-cache-mode full\n`);
if (part === 'refused') for (const u of ['demo', 'other']) rmSync(join(units, `gdrive-${u}.service`));
writeFileSync(join(units, 'gdrive-broken.service'), '[Service]\nExecStart=/usr/bin/something else\n');
writeFileSync(at('bin/xdg-open'), `#!/bin/sh\ncase "$1" in *.ods) exit 3;; esac\nreadlink /proc/$$/fd/2 > ${at('errors-go-to')}\nps -o pgid= $$ | tr -d ' ' > ${at('group')}; echo $$ >> ${at('group')}\nprintf '%s\\n' "$1" >> ${at('opened')}\n`, { mode: 0o755 });
// Apps the two Open buttons can use. Each writes down how it was started.
const apps = at('home/.local/share/applications'); mkdirSync(apps, { recursive: true });
const app = (file, name, category, exec) => writeFileSync(join(apps, `${file}.desktop`), `[Desktop Entry]\nType=Application\nName=${name}\nCategories=${category};\nExec=${exec}\n`);
for (const [file, says] of [['xdg-terminal-exec', 'default terminal'], ['test-term', 'Test Terminal'], ['test-files', 'Test Files']]) writeFileSync(at('bin', file), `#!/bin/sh\nprintf '%s|%s|%s\\n' '${says}' "$PWD" "$*" >> ${at('opened')}\n`, { mode: 0o755 });
app('test-term', 'Test Terminal', 'TerminalEmulator', 'test-term'); app('test-files', 'Test Files', 'FileManager', 'test-files %U');
writeFileSync(at('bin/code'), `#!/bin/sh\nprintf '%s\\n' "$1" >> ${at('in-code')}\n`, { mode: 0o755 });
// Stands in for systemd. Every call is written down.
writeFileSync(at('bin/systemctl'), `#!/bin/sh\necho "$*" >> ${at('systemctl-calls')}\ncase "$2" in\n is-enabled) cat ${at('unit')} 2>/dev/null || { echo not-found; exit 4; };;\n is-active) grep -q enabled ${at('unit')} && [ ! -e ${at('stopped')} ] && echo active || echo inactive;;\n enable) [ ! -e ${at('stuck')} ] && echo enabled > ${at('unit')} || { echo 'no luck' >&2; exit 1; };;\n disable) echo disabled > ${at('unit')};;\n *) exit 5;;\nesac\n`, { mode: 0o755 });
const lines = name => existsSync(at(name)) ? readFileSync(at(name), 'utf8') : '';
const opened = () => existsSync(at('opened')) ? readFileSync(at('opened'), 'utf8') : '';
const mounted = () => readFileSync('/proc/self/mounts', 'utf8').includes(` ${at('Demo Drive').replace(' ', '\\040')} fuse.rclone`);
const rclone = async () => { rmSync(at('run/gdrive-demo/rclone.sock'), { force: true }); const p = start('/usr/bin/rclone', ['--config', at('conf'), 'mount', `t:${at('remote')}`, at('Demo Drive'), '--cache-dir', at('cache'), '--vfs-cache-mode', 'full', '--vfs-write-back', '2s', '--bwlimit', '3M', '--dir-cache-time', part === 'google' ? '1h' : '1s', '--rc', '--rc-addr', `unix://${at('run/gdrive-demo/rclone.sock')}`]); await until('the mount', mounted); return p; };
const bus = `unix:path=${at('run/bus')}`; env.DBUS_SESSION_BUS_ADDRESS = bus;
// Starts nothing by itself, so this PC's real desktop services can't be pulled into the test.
writeFileSync(at('bus.conf'), `<busconfig><type>session</type><listen>${bus}</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>`);
const background = () => process.env.BACKGROUND ? start(resolve(process.env.BACKGROUND), []) : start(join(repo, 'target/debug/examples/link'), [at('state/uploads.json')]);
const end = p => new Promise(r => { if (p.exitCode !== null || p.signalCode) return r(); p.on('exit', r); p.kill('SIGKILL'); });

let id;
const wd = async (method, path, body) => { const r = await fetch(`http://127.0.0.1:${port}${path}`, { method, headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(20000) }); const j = await r.json(); if (j.value?.error) throw new Error(`${j.value.error}: ${j.value.message}`); return j.value; };
const js = (script, ...args) => wd('POST', `/session/${id}/execute/sync`, { script, args });
const shot = async name => { if (!shots) return; mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, `${name}.png`), Buffer.from(await wd('GET', `/session/${id}/screenshot`), 'base64')); };
const row = name => js(`const r=[...document.querySelectorAll('#rows>div')].find(r=>r.querySelector('[title]').title===arguments[0]); if(!r) return null; const b=r.getBoundingClientRect(); return {up:r.querySelector('[data-up]').innerText.trim(), x:Math.round(b.left+140), y:Math.round(b.top+20), on:r.getAttribute('aria-selected')}`, name);
const main = () => js(`return document.getElementById('main').innerText`), panel = () => js(`return document.getElementById('panel').innerText`), tray = () => js(`return document.getElementById('tray').innerText`), heading = () => js(`return document.querySelector('#crumb h1').innerText`);
const names = () => js(`return [...document.querySelectorAll('#rows>div>span:first-child [title]')].map(e=>e.title)`);
const click = async (name, times = 1, key) => {
  const r = await until(`row ${name}`, () => row(name)), press = [{ type: 'pointerDown', button: 0 }, { type: 'pointerUp', button: 0 }];
  const wait = Array(times * 2 + 1).fill({ type: 'pause' });
  await wd('POST', `/session/${id}/actions`, { actions: [{ type: 'pointer', id: 'm', parameters: { pointerType: 'mouse' }, actions: [{ type: 'pointerMove', x: r.x, y: r.y, duration: 0 }, ...Array(times).fill(press).flat()] }, ...(key ? [{ type: 'key', id: 'k', actions: [{ type: 'keyDown', value: key }, ...wait.slice(1), { type: 'keyUp', value: key }] }] : [])] });
  if (key) await wd('DELETE', `/session/${id}/actions`);
};
const KEY = { enter: '\uE007', down: '\uE015', end: '\uE010', back: '\uE003', esc: '\uE00C', shift: '\uE008', ctrl: '\uE009' };
const type = keys => wd('POST', `/session/${id}/actions`, { actions: [{ type: 'key', id: 'k', actions: [...keys].flatMap(value => [{ type: 'keyDown', value }, { type: 'keyUp', value }]) }] });
const popup = () => js(`const p = document.getElementById('transfers'); return p.dataset.open === 'true' ? 'open ' + p.innerText : ''`);
const move = (x, y, clicks = false) => wd('POST', `/session/${id}/actions`, { actions: [{ type: 'pointer', id: 'm', parameters: { pointerType: 'mouse' }, actions: [{ type: 'pointerMove', x, y, duration: 0 }, ...(clicks ? [{ type: 'pointerDown', button: 0 }, { type: 'pointerUp', button: 0 }] : [])] }] });
const middle = sel => js(`const b = document.querySelector(arguments[0]).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2].map(Math.round)`, sel);
const hover = async () => { await move(...await middle('#tray')); await until('the list opens', popup); }, away = async () => { await move(420, 20); await until('the list closes', async () => !(await popup())); };
const press = sel => js(`document.querySelector(arguments[0]).click()`, sel);
const says = (what, f, text, ms) => until(what, async () => (text instanceof RegExp ? text.test(await f()) : (await f()) === text), ms);
const upload = (name, text, ms) => until(`${name} says ${text}`, async () => { const u = (await row(name))?.up; return text instanceof RegExp ? text.test(u) : u === text; }, ms);

let tidying;
const tidy = () => tidying ??= (async () => {
  if (id) await wd('DELETE', `/session/${id}`).catch(() => {});
  for (const p of running.reverse()) await end(p);
  if (mounted()) execFileSync('fusermount3', ['-uz', at('Demo Drive')]);
  // Only ever removes the folder this test made, and only once nothing is mounted in it.
  if (!mounted()) rmSync(box, { recursive: true, force: true });
})();
for (const s of ['SIGINT', 'SIGTERM']) process.on(s, async () => { await tidy(); process.exit(1); });
setTimeout(async () => { console.log('FAIL  took too long'); await tidy(); process.exit(1); }, 150000).unref();

const checks = [];
// The upload checks copy many files in. Keeping those as well would only get in their way.
if (part !== 'storage') { mkdirSync(at('home/.local/state/skdrive'), { recursive: true }); writeFileSync(at('home/.local/state/skdrive/choices.json'), '{"new_files":"auto"}'); }
const check = async (name, f, of = 'window') => { if (of !== part) return; const t = Date.now(); try { await f(); console.log(`ok    ${name} (${((Date.now() - t) / 1000).toFixed(1)}s)`); } catch (e) { checks.push(name); console.log(`FAIL  ${name}: ${e.message}`); await shot(`failed-${checks.length}`).catch(() => {}); } };

try {
  start('weston', ['--backend=headless', '--renderer=pixman', '--socket=skd', '--width=1400', '--height=900', '--idle-time=0']);
  await until('the hidden display', () => existsSync(at('run/skd')));
  // A private message bus, so no notification or app chooser reaches this desktop.
  start('dbus-daemon', ['--nofork', `--config-file=${at('bus.conf')}`]); await until('the bus', () => existsSync(at('run/bus')));
  let mountedBy = await rclone();
  start('WebKitWebDriver', [`--port=${port}`]);
  const openWindow = async () => id = (await until('the window', () => wd('POST', '/session', { capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: join(repo, 'target/debug/skdrive'), args: [] } } } }), 20000)).sessionId;
  await openWindow();

  await check('opens the first connected drive, folders first, counting like a person', async () => {
    await until('the list', async () => (await names()).length);
    assert.deepEqual(await names(), ['Documents', 'Empty folder', 'Large folder', 'Pictures', 'Budget.ods', 'Film.mp4', 'Report 2.pdf', 'Report 10.pdf']);
    assert.match(await js(`return document.getElementById('drives').innerText`), /Disconnected[\s\S]*1 drive can’t be used/);
  });
  await check('the logo loads, with lettering to match each theme, and a simpler one when narrow', async () => {
    const logos = () => js(`return [...document.querySelectorAll('aside>div:first-child img')].filter(i=>i.offsetWidth&&i.naturalWidth).map(i=>i.getAttribute('src'))`), theme = await js(`return document.documentElement.dataset.theme`);
    for (const t of ['light', 'dark']) { await js(`document.documentElement.dataset.theme=arguments[0]`, t); await until(`the ${t} logo`, async () => (await logos()).join() === `logo.svg,name-${t}.svg`); await shot(`0-logo-${t}`); }
    await js(`document.documentElement.dataset.theme=arguments[0]`, theme);
    await wd('POST', `/session/${id}/window/rect`, { width: 640, height: 600 }); await until('the small logo', async () => (await logos()).join() === 'logo-small.svg'); await shot('0-logo-narrow');
    await wd('POST', `/session/${id}/window/rect`, { width: 1280, height: 760 });
  });
  await check('without the background program, browsing works and nothing is called safe', async () => {
    await upload('Film.mp4', 'Unknown'); assert.match(await tray(), /Upload status is off/); await shot('1-background-off');
    await hover(); await says('the offer', popup, /Turn it on/); await press('#transfers [data-start]');
    await says('the reason', () => js(`return document.getElementById('toasts').innerText`), /couldn’t be turned on|isn’t installed/);
    await away(); assert.match(await heading(), /demo/i);
  });
  let bg = background();
  await check('with only a drive it can’t use, it never says that nothing is waiting', async () => {
    await says('the warning', tray, /^Can’t check uploads\n+Keep the originals for now/); assert.match(await main(), /1 drive can’t be used[\s\S]*Keep the originals/); await shot('r1-refused');
    await press('#main [data-why]'); await says('the reason', main, /Drives SKDrive can’t use[\s\S]*gdrive-broken/);
  }, 'refused');
  const kept = (...p) => at('SKDrive Kept', 'Demo Drive', ...p), stored = name => js(`return [...document.querySelectorAll('#rows>div')].find(r=>r.querySelector('[title]').title===arguments[0])?.querySelector('[data-keep]').innerText.trim()`, name);
  const store = (name, text, ms) => until(`${name} is stored as ${text}`, async () => { const s = await stored(name); return text instanceof RegExp ? text.test(s) : s === text; }, ms);
  const said = () => js(`return document.getElementById('toasts').innerText`), menu = () => js(`return document.getElementById('menu').innerText`);
  const menuOn = name => js(`[...document.querySelectorAll('#rows>div')].find(r=>r.querySelector('[title]').title===arguments[0]).querySelector('[data-more]').click()`, name);
  await check('Policy in the right-click menu keeps a file, ticks it, and can be undone', async () => {
    await store('Report 2.pdf', 'Automatic'); await menuOn('Report 2.pdf'); await press('#menu [data-policy]');
    await says('the choices', menu, /Always on PC[\s\S]*Keep on PC for 30 Days[\s\S]*Automatic[\s\S]*Cloud only[\s\S]*1\.8 MB to download again/i); await shot('p1-menu');
    assert.equal(await js(`return document.querySelector('#menu [aria-checked=true]').dataset.choose`), 'auto');
    await press('#menu [data-choose=keep]'); await says('the message', said, /Report 2.pdf: Always on PC/); await store('Report 2.pdf', 'Always on PC'); await shot('p2-kept');
    assert(readFileSync(kept('Report 2.pdf')).equals(readFileSync(at('remote/Report 2.pdf'))));
    await click('Report 2.pdf'); await until('the panel has it', () => js(`return document.querySelector('#panel [data-act=policy-keep]')?.getAttribute('aria-checked') === 'true'`));
    await js(`[...document.querySelectorAll('#toasts button')].at(-1).click()`); await store('Report 2.pdf', 'Automatic'); await until('the copy goes', () => !existsSync(kept('Report 2.pdf'))); assert(existsSync(at('remote/Report 2.pdf')));
  }, 'storage');
  await check('a folder’s choice covers its files, one inside it can differ, and several can be chosen at once', async () => {
    await click('Documents'); await says('the panel', panel, /Where to keep[\s\S]*Always on PC[\s\S]*Cloud only/); await until('the cost', async () => /41 KB to download again/.test(await panel())); await press('#panel [data-act=policy-keep]');
    await store('Documents', 'Always on PC'); await until('the copies', () => existsSync(kept('Documents/Notes.txt')) && existsSync(kept('Documents/Letter & <b>bold.odt')));
    await click('Documents', 2); await store('Notes.txt', 'Always on PC'); await click('Notes.txt'); await says('where it comes from', panel, /Follows the folder Documents/); await shot('p3-folder');
    await press('#panel [data-act=policy-cloud]'); await store('Notes.txt', 'Cloud only'); await until('its copy goes', () => !existsSync(kept('Documents/Notes.txt'))); assert(existsSync(kept('Documents/Letter & <b>bold.odt')));
    await press('#up'); await click('Budget.ods'); await click('Report 10.pdf', 1, KEY.ctrl); await menuOn('Report 10.pdf'); await press('#menu [data-policy]'); await shot('p4-several'); await press('#menu [data-choose=thirty]');
    await says('the message', said, /2 items: Keep on PC for 30 days/); await store('Budget.ods', 'Keep for 30 days'); await store('Report 10.pdf', 'Keep for 30 days');
  }, 'storage');
  await check('a copied file gets the policy for new files, and Cloud only waits for its upload', async () => {
    writeFileSync(at('source.zip'), Buffer.alloc(18e6, 1)); copyFileSync(at('source.zip'), at('Demo Drive/New.zip'));
    await store('New.zip', 'Kept after upload'); await menuOn('New.zip'); await press('#menu [data-policy]'); await press('#menu [data-choose=cloud]'); await store('New.zip', 'Cloud only after upload'); await shot('p5-after-upload');
    await upload('New.zip', 'On Google', 30000); await store('New.zip', 'Cloud only'); assert.equal(statSync(at('remote/New.zip')).size, 18e6); assert(!existsSync(kept('New.zip')));
    copyFileSync(at('source.zip'), at('Demo Drive/New 2.zip')); await store('New 2.zip', 'Always on PC', 40000); assert(readFileSync(kept('New 2.zip')).equals(readFileSync(at('source.zip'))));
  }, 'storage');
  await check('Settings sets the policy for new files, and shows what is kept', async () => {
    await press('#nav-settings'); await says('the settings', main, /Policy for new files[\s\S]*Kept files[\s\S]*SKDrive Kept/); assert.equal(await js(`return document.getElementById('new-files').value`), 'keep'); await shot('p6-settings');
    await js(`const s = document.getElementById('new-files'); s.value = 'auto'; s.dispatchEvent(new Event('change'))`); await says('the message', said, /New files: Automatic/); await until('it is saved', () => JSON.parse(readFileSync(at('home/.local/state/skdrive/choices.json'))).new_files === 'auto');
    await press('#open-kept'); await until('the folder opens', () => opened().includes('SKDrive Kept')); await press('#back');
  }, 'storage');
  await check('a kept file opens from its copy, a rename keeps its choice, and an edit reaches Google', async () => {
    await click('Report 10.pdf', 2); await until('the copy opens', () => opened().includes(kept('Report 10.pdf')));
    await click('Report 10.pdf'); await press('#panel [data-act=rename]'); await js(`const b = document.querySelector('#rows input'); b.value = 'Renamed.pdf'; b.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
    await store('Renamed.pdf', 'Keep for 30 days', 20000); assert(existsSync(kept('Renamed.pdf')) && !existsSync(kept('Report 10.pdf')));
    writeFileSync(kept('Renamed.pdf'), 'edited'); await until('Google has the edit', () => readFileSync(at('remote/Renamed.pdf'), 'utf8') === 'edited', 25000);
  }, 'storage');
  await check('deleting a kept file takes its copy too, and an unsent edit never comes back', async () => {
    put('Gone.txt', 50); await until('it is listed', async () => { await js(`window.dispatchEvent(new Event('focus'))`); return row('Gone.txt'); }); await menuOn('Gone.txt'); await press('#menu [data-policy]'); await press('#menu [data-choose=keep]'); await store('Gone.txt', 'Always on PC');
    writeFileSync(kept('Gone.txt'), 'edited'); await click('Gone.txt'); await press('#panel [data-act=delete]'); await press('[data-ask=yes]'); await says('done', said, /Deleted Gone.txt/);
    await until('the copy goes', () => !existsSync(kept('Gone.txt'))); await sleep(8000); assert(!existsSync(at('remote/Gone.txt')), 'it came back');
  }, 'storage');
  await check('without the background program nothing is claimed or changed', async () => {
    await end(bg); await store('Renamed.pdf', 'Unknown', 11000); await click('Budget.ods'); await says('the panel', panel, /Storage choices can’t be shown or changed/);
    await menuOn('Budget.ods'); await press('#menu [data-policy]'); await press('#menu [data-choose=cloud]'); await says('why', said, /isn’t running. Nothing was changed/); assert(existsSync(kept('Budget.ods'))); bg = background(); await store('Budget.ods', 'Keep for 30 days');
  }, 'storage');
  await check('with the drive gone, kept files are still listed and open', async () => {
    await end(mountedBy); execFileSync('fusermount3', ['-uz', at('Demo Drive')]); await says('the banner', main, /can’t be reached, so this shows only what is kept/, 20000);
    assert.deepEqual((await names()).sort(), ['Budget.ods', 'Documents', 'New 2.zip', 'Renamed.pdf']); await shot('p7-offline'); writeFileSync(at('opened'), ''); await click('Renamed.pdf', 2); await until('it opens', () => opened().includes(kept('Renamed.pdf')));
    mountedBy = await rclone(); await until('everything is back', async () => (await names()).includes('Film.mp4'), 20000);
  }, 'storage');
  // Here the mount remembers its lists for an hour, so only asking Google can find what was added elsewhere.
  const strip = () => js(`return document.getElementById('google')?.innerText ?? ''`), online = () => rmSync(at('offline'), { force: true });
  await check('a folder is only called empty once Google agrees', async () => {
    writeFileSync(at('slow'), ''); await click('Empty folder', 2); await says('it is checking', main, /Checking Google/); assert.doesNotMatch(await main(), /is empty/);
    await says('Google agrees', main, /This folder is empty/); rmSync(at('slow'));
  }, 'google');
  await check('files added elsewhere are named, though the mounted folder still looks empty', async () => {
    for (let i = 1; i <= 7; i++) put(`Empty folder/Added ${i}.txt`, 10); put('Empty folder/Sub/x', 1); put('Empty folder/<b>odd & "name"', 1);
    await type('\uE035'); await says('the names', main, /9 items on Google, not on this PC yet[\s\S]*Sub[\s\S]*And 4 more/); assert.doesNotMatch(await main(), /is empty/); assert.equal(await js(`return document.querySelectorAll('#main li b').length`), 0);
    assert.deepEqual(readdirSync(at('Demo Drive/Empty folder')), []); assert.match(await panel(), /0 items on this PC, 9 more on Google/); await shot('g1-empty');
  }, 'google');
  await check('without an answer from Google nothing is called empty', async () => {
    writeFileSync(at('offline'), ''); await press('#up'); await until('rows', () => row('Empty folder')); await says('the line', strip, /couldn’t be asked just now/); await shot('g2-offline-list');
    await click('Empty folder', 2); await says('the message', main, /Google couldn’t be asked[\s\S]*doesn’t mean the folder is empty/); await shot('g3-offline-empty'); online();
    await type('\uE035'); await says('it recovers', main, /9 items on Google/); await press('#up'); await until('rows', () => row('Film.mp4'));
  }, 'google');
  await check('above a list, extra names show without disturbing it, and hidden files are never named', async () => {
    put('Hidden/secret.txt', 1); put('From the website.pdf', 10); await click('Film.mp4'); await type('\uE035');
    await says('the strip', strip, /1 item on Google, not on this PC yet[\s\S]*From the website.pdf/); assert.doesNotMatch(await strip(), /Hidden/); assert.equal((await row('Film.mp4')).on, 'true'); assert(!(await names()).includes('From the website.pdf'));
    for (const t of ['light', 'dark']) { await js(`document.documentElement.dataset.theme=arguments[0]`, t); await sleep(200); await shot(`g4-strip-${t}`); }
  }, 'google');
  await check('a waiting file is an ordinary row, and one deleted here is not called missing', async () => {
    writeFileSync(at('Demo Drive/Mine.txt'), 'x'); await type('\uE035'); await until('it is listed', () => row('Mine.txt')); await sleep(1500); assert.doesNotMatch(await strip(), /Mine/);
    await until('it uploads', () => existsSync(at('remote/Mine.txt'))); rmSync(at('Demo Drive/Mine.txt')); await type('\uE035'); await until('it goes', async () => !(await row('Mine.txt'))); await sleep(1500); assert.doesNotMatch(await strip(), /Mine/);
  }, 'google');
  await check('once the mount catches up they are ordinary rows', async () => {
    mountedBy.kill('SIGHUP'); await until('the row', () => row('From the website.pdf'), 20000); await says('the strip goes', strip, ''); await press('#nav-settings'); await press('#back');
  }, 'google');
  await check('going quickly through folders asks Google only about the last one, and only ever reads', async () => {
    await until('rows', () => row('Documents')); await sleep(1500); const before = lines('asked').split('\n').length;
    for (let i = 0; i < 5; i++) { await js(`document.querySelector('#rows')`); await click('Pictures', 2); await says('in', heading, 'Pictures'); await press('#up'); await says('out', heading, /demo/i); await until('rows', () => row('Pictures')); }
    await sleep(2500); const asked = lines('asked').trim().split('\n'); assert(asked.length - before < 8, `${asked.length - before} questions`); assert(asked.every(a => /^(lsjson|--config \S+ lsjson) /.test(a)), asked.find(a => !/lsjson/.test(a)));
  }, 'google');
  await check('the states arrive by themselves, and a file with no record says Nothing waiting', async () => {
    await upload('Film.mp4', 'Nothing waiting'); assert.match(await tray(), /^Idle\n+No uploads waiting/); assert.equal(await js(`return document.getElementById('status').dataset.busy`), 'false');
    await click('Report 2.pdf'); await says('the advice', panel, /check it on Google before deleting/); await shot('2-browsing');
  });
  await check('a copied file goes Waiting, Uploading, On Google, and never looks safe early', async () => {
    writeFileSync(at('source.zip'), Buffer.alloc(24e6, 1)); copyFileSync(at('source.zip'), at('Demo Drive/New backup.zip'));
    const seen = []; let shown = false;
    await until('On Google', async () => {
      const u = (await row('New backup.zip'))?.up; if (u && seen.at(-1) !== u) seen.push(u);
      if (u === 'On Google') assert.equal(statSync(at('remote/New backup.zip')).size, 24e6);
      if (/Uploading \d/.test(u) && !shown) { shown = true; await click('New backup.zip'); await says('the panel', panel, /Keep the original/); await shot('3-uploading'); assert.match(await tray(), /^Uploading…/); assert.equal(await js(`return document.getElementById('status').dataset.busy`), 'true'); await hover(); await says('the pop-up', popup, /Current \(1\)[\s\S]*New backup.zip[\s\S]*Uploading \d+%/); await until('its bar', () => js(`return document.querySelectorAll('#transfers li .rounded-full').length > 0`)); await sleep(200); await shot('4-transfers'); assert((await names()).includes('Film.mp4'), 'the files stay in view'); await type(KEY.esc); assert.equal(await popup(), ''); await away(); }
      return u === 'On Google';
    }, 30000);
    console.log(`      ${[...new Set(seen.map(s => s.replace(/\d+/, 'N')))].join(' > ')}`);
    assert(seen.includes('Waiting') || seen.some(s => s.startsWith('Uploading')), seen.join()); assert(shown, 'no progress was seen'); assert(!seen.includes('Nothing waiting'), seen.join()); assert.equal(seen.at(-2), 'Finishing', seen.join());
    await click('New backup.zip'); await says('the panel', panel, /safe to delete the original/);
    await hover(); await says('finished', popup, /Completed \(1\)[\s\S]*New backup.zip/); await sleep(250); await shot('4-completed'); await press('[data-maximise]'); await says('the view', heading, 'Transfers'); assert.equal(await popup(), '', 'the box closes'); await says('the same file', main, /On Google \(1\)[\s\S]*New backup.zip[\s\S]*24 MB/); await shot('4-maximised'); await press('#back'); await says('back', heading, /demo/i); await until('rows', () => row('Film.mp4')); await away(); await hover(); await sleep(600); assert.match(await popup(), /Completed/, 'it stays open under the pointer'); await press('#transfers [data-file]'); await until('the file is shown', async () => (await row('New backup.zip'))?.on === 'true'); await away();
    const spot = await middle('#tray'); await move(...spot); await until('the list opens', popup); await move(...spot, true); await says('a click opens the view', heading, 'Transfers'); assert.equal(await popup(), ''); await away(); await press('#back'); await says('back', heading, /demo/i); await until('rows', () => row('Film.mp4')); await click('New backup.zip');
  });
  await check('killing the background program makes everything Unknown, and it recovers', async () => {
    writeFileSync(at('Demo Drive/Documents/Short stay.zip'), Buffer.alloc(1e5, 3)); await hover(); await says('its folder', popup, /Completed \(2\)[\s\S]*Short stay.zip\s+Demo Drive \/ Documents\s+On Google/); await away();
    await end(bg); rmSync(at('Demo Drive/Documents/Short stay.zip')); await upload('New backup.zip', 'Unknown', 11000); await says('the panel', panel, /can’t be checked/);
    bg = background(); await upload('New backup.zip', 'On Google');
    await hover(); await says('the deleted file has no tick', popup, /Completed \(1\)[\s\S]*No longer in the drive \(1\)[\s\S]*Short stay.zip/); await sleep(250); await shot('4-gone'); await away();
  });
  await check('double-click opens a folder; keyboard goes in and back', async () => {
    await click('Documents', 2); await says('the folder', heading, 'Documents'); await until('its files', async () => (await names()).includes('Letter & <b>bold.odt'));
    await type(KEY.back); await says('the parent', heading, /demo/i); await until('it is selected', async () => (await row('Documents'))?.on === 'true');
    await type([KEY.down, KEY.enter]); await says('the next folder', heading, 'Empty folder'); await says('empty', main, /This folder is empty/);
    await press('#back'); await says('back', heading, /demo/i);
  });
  await check('selecting several, sorting and searching', async () => {
    await click('Budget.ods'); await click('Report 2.pdf', 1, KEY.shift); await says('four', panel, /4 items selected/);
    await click('Budget.ods', 1, KEY.ctrl); await says('three', panel, /3 items selected/);
    await press('[data-sort=size]'); await press('[data-sort=size]'); assert.equal((await names()).filter(n => /\./.test(n))[0], 'New backup.zip'); await press('[data-sort=name]');
    await js(`const s=document.getElementById('search'); s.value='report'; s.dispatchEvent(new Event('input'))`); assert.deepEqual(await names(), ['Report 2.pdf', 'Report 10.pdf']);
    await js(`const s=document.getElementById('search'); s.value='zzz'; s.dispatchEvent(new Event('input'))`); assert.match(await main(), /Nothing here matches “zzz”/);
    await js(`const s=document.getElementById('search'); s.value=''; s.dispatchEvent(new Event('input'))`);
  });
  await check('opening downloads first with progress, can be stopped, then opens in its app', async () => {
    await click('Film.mp4', 2); await upload('Film.mp4', /Downloading \d+%/); assert.equal(opened(), ''); await shot('5-downloading');
    await press('[data-act=stop]'); await says('stopped', () => js(`return document.getElementById('toasts').innerText`), /Download stopped/); await sleep(500); assert.equal(opened(), '');
    await click('Film.mp4', 2); await until('it opened', () => opened().includes('/Film.mp4'), 20000);
    assert.equal(readFileSync(at('errors-go-to'), 'utf8').trim(), '/dev/null'); const [group, self] = readFileSync(at('group'), 'utf8').trim().split('\n'); assert.equal(group, self, 'the app shares SKDrive’s group');
  });
  const toasts = () => js(`return document.getElementById('toasts').innerText`), focus = () => js(`return document.activeElement.innerText || document.activeElement.dataset.act`);
  await check('a file no app knows opens the app chooser, and says so if there is none', async () => {
    await click('Budget.ods', 2); await says('no chooser', toasts, /Budget.ods wasn’t opened. The list of apps couldn’t be shown/);
    start(join(repo, 'target/debug/examples/chooser'), [at('asked'), at('Picked folder')]); await sleep(500); await js(`document.getElementById('toasts').replaceChildren()`);
    await click('Budget.ods', 2); await until('the chooser', () => lines('asked') === `${at('Demo Drive/Budget.ods')} ask=true\n`);
    await upload('Budget.ods', /Nothing waiting|On Google/); assert.equal(await toasts(), '', 'closing the chooser is not an error');
  });
  await check('the arrow beside Open offers Open with… and Open with VS Code, by mouse and keyboard', async () => {
    const before = opened(); await click('Report 10.pdf'); await press('[data-act=more]'); assert.deepEqual(await js(`return [...document.querySelectorAll('[role=menuitem]')].map(e => e.innerText.trim())`), ['Open with…', 'Open with VS Code']);
    const b = await js(`const b=document.querySelector('#panel [role=menu]').getBoundingClientRect(),p=document.getElementById('panel').getBoundingClientRect(); return [b.left>=p.left, b.right<=p.right, b.bottom<=innerHeight]`); assert.deepEqual(b, [true, true, true]); await shot('9-open-menu');
    await type(KEY.down); assert.match(await focus(), /VS Code/); await type(KEY.down); assert.match(await focus(), /Open with…/); await type(KEY.esc); assert.equal(await focus(), 'more'); assert.equal(await js(`return !!document.querySelector('#panel [role=menu]')`), false);
    await type(KEY.down); await type(KEY.down); await type(KEY.enter); await until('VS Code', () => lines('in-code') === `${at('Demo Drive/Report 10.pdf')}\n`);
    await until('ready', () => js(`return document.querySelector('[data-act=more]') && document.querySelector('[data-up]') && !document.getElementById('rows').innerText.includes('Opening')`));
    await press('[data-act=more]'); await press('[data-act=chooser]'); await until('the chooser', () => lines('asked').endsWith('/Report 10.pdf ask=true\n')); assert.equal(opened(), before, 'the default app stays out of it');
    await click('Report 2.pdf'); await press('[data-act=more]'); await click('Report 10.pdf'); assert.equal(await js(`return !!document.querySelector('#panel [role=menu]')`), false, 'clicking elsewhere closes the menu');
    await click('Documents'); await press('[data-act=more]'); assert.deepEqual(await js(`return [...document.querySelectorAll('[role=menuitem]')].map(e => e.innerText.trim())`), ['Open with VS Code']); await press('[data-act=code]'); await until('the folder in VS Code', () => lines('in-code').endsWith('/Demo Drive/Documents\n'));
  });
  await check('Open and Open in Terminal use the system defaults, for a folder, a file and the open folder', async () => {
    const lands = (what, line) => until(what, () => opened().split('\n').includes(line)), drive = at('Demo Drive');
    await click('Documents'); await press('[data-act=open]'); await lands('the file explorer', join(drive, 'Documents')); assert.match(await heading(), /demo/i); await shot('9-open-buttons');
    await press('[data-act=terminal]'); await lands('the terminal', `default terminal|${drive}/Documents|`);
    await click('Report 2.pdf'); await press('[data-act=terminal]'); await lands("the file's folder", `default terminal|${drive}|`);
    await click('Pictures', 2); await says('the folder', heading, 'Pictures'); await until('its files', async () => (await names()).includes('Holiday'));
    await press('[data-act=open]'); await lands('the open folder', join(drive, 'Pictures')); await press('#back'); await says('back', heading, /demo/i);
  });
  await check('Settings chooses the apps, remembers them, and a removed one falls back', async () => {
    const pickApp = (kind, name) => js(`const s=document.getElementById(arguments[0]+'-app'); s.value=[...s.options].find(o=>o.text===arguments[1]).value; s.dispatchEvent(new Event('change'))`, kind, name);
    const chosen = kind => js(`const s=document.getElementById(arguments[0]+'-app'); return s.options[s.selectedIndex].text`, kind), lines = () => opened().split('\n').filter(Boolean);
    await press('#nav-settings'); await until('the apps', () => js(`return [...document.querySelectorAll('option')].some(o=>o.text==='Test Files')`));
    assert.match(await chosen('files'), /^System default/); await pickApp('files', 'Test Files'); await pickApp('terminal', 'Test Terminal'); await shot('10-settings');
    await press('#back'); await click('Empty folder'); await press('[data-act=open]'); await until('the chosen explorer', () => lines().at(-1) === `Test Files|${lines().at(-1).split('|')[1]}|file://${at('Demo%20Drive/Empty%20folder')}`);
    await press('[data-act=terminal]'); await until('the chosen terminal', () => lines().at(-1) === `Test Terminal|${at('Demo Drive/Empty folder')}|`);
    const kept = await js(`return [localStorage.getItem('files-app'), localStorage.getItem('terminal-app')]`); assert.deepEqual(kept, ['test-files', 'test-term']);
    rmSync(join(apps, 'test-term.desktop')); await press('[data-act=terminal]'); await until('the system default', () => lines().at(-1) === `default terminal|${at('Demo Drive/Empty folder')}|`);
    await press('#nav-settings'); await until('the default is shown', async () => /^System default/.test(await chosen('terminal'))); assert.equal(await chosen('files'), 'Test Files');
    await sleep(1000); await wd('DELETE', `/session/${id}`); await openWindow(); await until('the window is back', async () => (await names()).length);
    await press('#nav-settings'); await until('it is remembered after a restart', async () => (await chosen('files')) === 'Test Files'); await shot('11-settings-restarted'); await press('#back');
  });
  await check('Settings turns the background program off and on, and never touches a drive', async () => {
    const sw = () => js(`const s = document.getElementById('background'); return s && { on: s.checked, off: s.disabled, says: document.getElementById('background-about').innerText }`), flip = () => press('#background');
    const reopen = async () => { await press('#back'); await says('the drive', heading, /demo|empty|pictures/i); await press('#nav-settings'); };
    rmSync(at('unit'), { force: true }); await press('#nav-settings'); await until('not installed', async () => { const s = await sw(); return s?.off && !s.on && /isn’t installed/.test(s.says); });
    writeFileSync(at('unit'), 'enabled\n'); await reopen(); await until('on', async () => { const s = await sw(); return s.on && !s.off && /^Shows upload/.test(s.says); }); await shot('12-background-on');
    assert.match(await main(), /doesn’t stop your drives/);
    await flip(); await until('off', async () => { const s = await sw(); return !s.on && !s.off; }); assert.equal(lines('unit'), 'disabled\n'); await shot('13-background-off');
    writeFileSync(at('stuck'), ''); await flip(); await says('why not', () => js(`return document.getElementById('toasts').innerText`), /couldn’t be turned on. no luck/); await until('still off', async () => { const s = await sw(); return !s.on && !s.off; }); rmSync(at('stuck'));
    await flip(); await until('on again', async () => (await sw()).on); assert.equal(lines('unit'), 'enabled\n');
    writeFileSync(at('stopped'), ''); await reopen(); await until('closed from the top bar', async () => { const s = await sw(); return s.on && /Not running now/.test(s.says); });
    const calls = lines('systemctl-calls').trim().split('\n'); assert.ok(calls.includes('--user disable --now skdrive-background.service') && calls.includes('--user enable --now skdrive-background.service')); assert.ok(calls.every(c => c.startsWith('--user ') && c.endsWith(' skdrive-background.service')), calls.join());
    await press('#back'); await until('rows', async () => (await names()).length);
  });
  await check('right-click offers the right actions for a folder, a file and empty space', async () => {
    const items = () => js(`return [...document.querySelectorAll('#menu:not(.hidden) [role=menuitem]')].map(e => e.querySelector('span').innerText)`), last = () => opened().trim().split('\n').at(-1);
    const right = async (x, y) => wd('POST', `/session/${id}/actions`, { actions: [{ type: 'pointer', id: 'm', parameters: { pointerType: 'mouse' }, actions: [{ type: 'pointerMove', x, y, duration: 0 }, { type: 'pointerDown', button: 2 }, { type: 'pointerUp', button: 2 }] }] });
    const on = async name => { const r = await until(name, () => row(name)); await right(r.x, r.y); }, pick = name => js(`[...document.querySelectorAll('#menu [role=menuitem]')].find(e => e.querySelector('span').innerText === arguments[0]).click()`, name);
    const gone = () => js(`return document.getElementById('menu').classList.contains('hidden')`), inside = () => js(`const b=document.getElementById('menu').getBoundingClientRect(); return b.left>=0&&b.top>=0&&b.right<=innerWidth&&b.bottom<=innerHeight`);
    const change = ['Policy', 'Download to Desktop', 'Download to…', 'Rename', 'Delete'];
    await click('Budget.ods'); await on('Documents'); assert.deepEqual(await items(), ['Open in SKDrive', 'Open in Test Files', 'Open in Terminal', 'Open with VS Code', ...change]);
    assert.equal((await row('Documents')).on, 'true'); assert.equal((await row('Budget.ods')).on, 'false'); assert(await inside()); await shot('12-right-click');
    await pick('Open in Terminal'); await until('the terminal', () => last() === `default terminal|${at('Demo Drive/Documents')}|`); assert(await gone());
    await on('Documents'); await pick('Open in Test Files'); await until('the explorer', () => last().endsWith(`|file://${at('Demo%20Drive/Documents')}`));
    await on('Report 10.pdf'); assert.deepEqual(await items(), ['Open', 'Open with…', 'Open with VS Code', 'Show Folder in Test Files', 'Open in Terminal', ...change]); await shot('13-right-click-file');
    await pick('Show Folder in Test Files'); await until('its folder', () => last().endsWith(`|file://${at('Demo%20Drive')}`));
    await on('Report 10.pdf'); await pick('Open with VS Code'); await until('VS Code', () => lines('in-code').endsWith('/Report 10.pdf\n')); await upload('Report 10.pdf', /Nothing waiting|On Google/);
    await on('Report 10.pdf'); await type(KEY.esc); assert(await gone()); await type(KEY.down); assert.equal(await js(`return document.activeElement.id`), 'list', 'the list has the keyboard again');
    await on('Documents'); await type(KEY.enter); await says('the folder', heading, 'Documents'); await until('its files', async () => (await names()).includes('Notes.txt')); await right(500, 600); assert.deepEqual(await items(), ['Open in Test Files', 'Open in Terminal', 'Open with VS Code', 'Refresh']);
    await pick('Open in Terminal'); await until('here', () => last() === `default terminal|${at('Demo Drive/Documents')}|`); await press('#back'); await says('back', heading, /demo/i); await until('rows', () => row('Documents'));
    await click('Report 2.pdf'); await js(`document.getElementById('list').dispatchEvent(new KeyboardEvent('keydown', { key: 'ContextMenu', bubbles: true, cancelable: true }))`); assert.equal((await items())[0], 'Open'); await click('Documents'); assert(await gone(), 'clicking elsewhere closes it');
    await js(`document.querySelector('[data-more]').click()`); assert.equal((await items())[0], 'Open in SKDrive'); assert(await inside()); await type(KEY.esc);
    await right(970, 750); assert(await inside(), 'it fits in the corner'); await type(KEY.esc);
    await click('Budget.ods'); await click('Report 2.pdf', 1, KEY.ctrl); await on('Budget.ods'); assert.deepEqual(await items(), ['Policy', 'Download to Desktop', 'Download to…', 'Delete']); assert.equal((await row('Report 2.pdf')).on, 'true', 'both stay selected'); await type(KEY.esc);
  });
  const clear = () => js(`document.getElementById('toasts').replaceChildren()`), key = (key, more = {}) => js(`document.getElementById('list').dispatchEvent(new KeyboardEvent('keydown', { key: arguments[0], bubbles: true, cancelable: true, ...arguments[1] }))`, key, more), same = (a, b) => assert(readFileSync(at(a)).equals(readFileSync(at(b))), `${a} differs from ${b}`);
  await check('Shared with me can be looked at, opened and downloaded, and never changed', async () => {
    await until('the list', async () => (await names()).length);
    assert.deepEqual(await js(`return [...document.querySelectorAll('#drives [data-drive]')].map(b => [b.dataset.drive, !!b.querySelector('.ph-users')])`), [['other', false], ['demo', true]]);
    await click('Budget.ods'); await says('the panel', panel, /Shared with you[\s\S]*Google’s website/); await shot('s1-shared');
    assert.match(await panel(), /Download/); assert.doesNotMatch(await panel(), /Rename|Delete|Where to keep|original/);
    await menuOn('Budget.ods'); assert.match(await menu(), /Open[\s\S]*Download to Desktop/); assert.doesNotMatch(await menu(), /Rename|Delete|Policy/); await shot('s2-menu'); await type(KEY.esc);
    for (const k of ['Delete', 'F2']) { await js(`document.getElementById('toasts').replaceChildren()`); await key(k); await says(`the reason after ${k}`, said, /Budget.ods wasn’t changed/); }
    assert.equal(await js(`return document.getElementById('ask').open`), false);
    // Asked behind the page's back, too.
    const ask = (command, more) => wd('POST', `/session/${id}/execute/async`, { script: `const done = arguments[2]; window.__TAURI__.core.invoke(arguments[0], arguments[1]).then(() => done('changed'), e => done(e.kind))`, args: [command, { drive: 'demo', path: 'Budget.ods', ...more }] });
    assert.equal(await ask('delete_item', {}), 'read_only'); assert.equal(await ask('rename_item', { name: 'x.ods' }), 'read_only'); assert(existsSync(at('remote/Budget.ods')));
    await press('#panel [data-act=save]'); await until('the download', () => existsSync(at('home/Desktop/Budget.ods')));
  }, 'shared');
  await check('Download copies files and folders whole, keeps what is there, and can be stopped', async () => {
    const desktop = () => readdirSync(at('home/Desktop')).sort(); await clear();
    await click('Report 2.pdf'); await press('#panel [data-act=save]'); await says('done', toasts, 'Downloaded Report 2.pdf to Desktop'); same('home/Desktop/Report 2.pdf', 'remote/Report 2.pdf');
    writeFileSync(at('home/Desktop/Report 2.pdf'), 'mine'); await clear(); await key('d', { ctrlKey: true }); await says('a new name', toasts, 'Downloaded Report 2.pdf to Desktop as Report 2 (1).pdf'); assert.equal(readFileSync(at('home/Desktop/Report 2.pdf'), 'utf8'), 'mine');
    await clear(); await click('Documents'); await click('Pictures', 1, KEY.ctrl); await press('#panel [data-act=save]'); await says('both', toasts, 'Downloaded 2 items to Desktop', 20000); same('home/Desktop/Pictures/Holiday/beach.jpg', 'remote/Pictures/Holiday/beach.jpg'); assert.equal(readdirSync(at('home/Desktop/Documents')).length, 2);
    put('Slow.bin', 12e6); await until('it is listed', async () => { await key('F5'); return row('Slow.bin'); }); await clear(); await click('Slow.bin'); await key('d', { ctrlKey: true }); await upload('Slow.bin', /Downloading \d+%/); await shot('14-downloading'); assert.match(await tray(), /^Downloading…/); await hover(); await says('the list', popup, /Current \(1\)[\s\S]*Slow.bin[\s\S]*\d+%[\s\S]*Stop/); await sleep(200); await shot('18-downloads'); await click('Slow.bin'); await until('it closes', async () => !(await popup())); assert(!desktop().includes('Slow.bin'), 'it has no name until it is whole');
    await press('#panel [data-act=stop]'); await says('stopped', toasts, 'Download stopped'); await until('nothing left behind', () => !desktop().some(n => n.endsWith('.part'))); assert.deepEqual(desktop(), ['Documents', 'Pictures', 'Report 2 (1).pdf', 'Report 2.pdf']);
    await says('idle again', tray, /^Idle/);
    await clear(); await key('d', { ctrlKey: true }); await upload('Slow.bin', /Downloading \d+%/); await hover(); await until('Stop', () => js(`return !!document.querySelector('[data-stop]')`)); await press('[data-stop]'); await says('stopped', toasts, 'Download stopped'); assert.match(await popup(), /Completed/, 'it stays open'); await away();
    mkdirSync(at('Picked folder')); await clear(); await click('Budget.ods'); await js(`document.querySelector('[aria-selected=true] [data-more]').click()`); await js(`[...document.querySelectorAll('#menu [role=menuitem]')].find(e => e.innerText.includes('Download to…')).click()`); await says('the picked folder', toasts, 'Downloaded Budget.ods to Picked folder'); same('Picked folder/Budget.ods', 'remote/Budget.ods');
    put('Plan.docx', 0); await until('it is listed', async () => { await key('F5'); return row('Plan.docx'); }); await clear(); await click('Plan.docx'); await key('d', { ctrlKey: true }); await says('why not', toasts, /1 Google document can’t be downloaded/);
  });
  await check('Rename works in the list, refuses a used name, and follows a file that is uploading', async () => {
    const typed = () => js(`return document.activeElement.ariaLabel === 'New name' ? document.activeElement.value.slice(document.activeElement.selectionStart, document.activeElement.selectionEnd) : null`);
    const f2 = async name => { await click(name); await type(['\uE032']); await until('the box', typed); };
    // The driver types capitals as small letters, so the name is put in directly.
    const save = async name => { await js(`document.activeElement.value = arguments[0]`, name); await type(KEY.enter); };
    await f2('Plan.docx'); assert.equal(await typed(), 'Plan', 'the ending stays'); await shot('15-renaming'); await type('Idea'); await type(KEY.esc); assert.equal(await js(`return document.activeElement.id`), 'list'); assert((await names()).includes('Plan.docx'));
    await clear(); await f2('Plan.docx'); await save('Report 2.pdf'); await says('it is used', toasts, /already used/); assert.equal(await js(`return document.activeElement.ariaLabel`), 'New name'); assert(existsSync(at('remote/Plan.docx')));
    await type(KEY.esc); await f2('Plan.docx'); await save('My <b>plan.docx'); await until('the new name', async () => (await row('My <b>plan.docx'))?.on === 'true'); assert(existsSync(at('remote/My <b>plan.docx')) && !existsSync(at('remote/Plan.docx')));
    await click('Pictures'); await press('#panel [data-act=rename]'); await until('the box', typed); await save('Photos'); await until('the folder', () => row('Photos')); assert(existsSync(at('remote/Photos/Holiday/beach.jpg')));
    writeFileSync(at('moving'), Buffer.alloc(18e6, 5)); copyFileSync(at('moving'), at('Demo Drive/Moving.bin')); await until('it is listed', async () => { await key('F5'); return row('Moving.bin'); }); await upload('Moving.bin', /Uploading \d/); await f2('Moving.bin'); await save('Moved.bin');
    await until('the new name', () => row('Moved.bin')); await upload('Moved.bin', 'On Google', 25000); same('remote/Moved.bin', 'moving'); assert(!existsSync(at('remote/Moving.bin')), 'the old name is gone');
  });
  await check('Delete always asks, warns about unfinished uploads, and removes only what was chosen', async () => {
    const ask = () => js(`const d = document.getElementById('ask'); return d.open ? d.innerText : ''`), answer = a => press(`[data-ask=${a}]`), left = () => readdirSync(at('remote')).sort();
    put('Old.txt', 500); put('Old folder/a/b.txt', 500); put('Two.txt', 5); await until('they are listed', async () => { await key('F5'); return await row('Old.txt') && row('Two.txt'); }); const before = left();
    await click('Old.txt'); await key('Delete'); await says('the question', ask, /Delete “Old.txt”\?[\s\S]*not only from this PC[\s\S]*other people share/); assert.equal(await js(`return document.activeElement.dataset.ask`), 'no', 'Cancel is ready first'); await shot('16-delete');
    await type(KEY.enter); assert.equal(await ask(), ''); await key('Delete'); await until('it asks again', ask); await type(KEY.esc); await until('it closed', async () => !(await ask())); await sleep(300); assert.deepEqual(left(), before, 'nothing was deleted');
    await clear(); await press('#panel [data-act=delete]'); await until('the question', ask); await answer('yes'); await says('done', toasts, 'Deleted Old.txt'); assert.deepEqual(left(), before.filter(n => n !== 'Old.txt')); await until('it left the list', async () => !(await row('Old.txt')));
    await clear(); await click('Old folder'); await click('Two.txt', 1, KEY.ctrl); await key('Delete'); await says('both named', ask, /Delete 2 items\?[\s\S]*Old folder[\s\S]*Two.txt[\s\S]*Everything inside/); await answer('yes'); await says('both', toasts, 'Deleted 2 items'); assert.deepEqual(left(), before.filter(n => !n.startsWith('Old') && n !== 'Two.txt'));
    copyFileSync(at('source.zip'), at('Demo Drive/Unsent.zip')); await until('it is listed', async () => { await key('F5'); return row('Unsent.zip'); }); await upload('Unsent.zip', /Waiting|Uploading/); await click('Unsent.zip'); await key('Delete'); await says('the warning', ask, /only copy/); await shot('17-delete-unsent'); await answer('yes');
    await until('it left the list', async () => !(await row('Unsent.zip'))); await sleep(4000); assert(!existsSync(at('remote/Unsent.zip')), 'it never uploads');
  });
  await check('the status button is large, fits, and shows its picture in every size and theme', async () => {
    const look = () => js(`const b = document.getElementById('tray').getBoundingClientRect(), i = [...document.querySelectorAll('#tray img')].filter(i => i.offsetWidth && i.naturalWidth), s = document.getElementById('nav-settings').getBoundingClientRect(); return { pictures: i.map(i => i.getAttribute('src')), wide: i[0]?.offsetWidth, fits: b.left >= 0 && b.right <= document.querySelector('aside').offsetWidth && s.bottom <= innerHeight && b.top >= document.getElementById('drives').getBoundingClientRect().bottom }`);
    const theme = await js(`return document.documentElement.dataset.theme`);
    for (const [width, height, wide] of [[1280, 760, 128], [800, 420, 80], [640, 420, 28]]) {
      await wd('POST', `/session/${id}/window/rect`, { width, height });
      for (const t of ['light', 'dark']) { await js(`document.documentElement.dataset.theme=arguments[0]`, t); await until('it is drawn', async () => (await look()).wide === wide); assert.deepEqual(await look(), { pictures: [`phoenix-idle-${t}.svg`], wide, fits: true }, `${width}x${height} ${t}`); await sleep(200); await shot(`19-status-${width}-${t}`); await hover(); await sleep(250); const at = await js(`const p = document.getElementById('transfers').getBoundingClientRect(), s = document.querySelector('aside').offsetWidth; const narrow = innerWidth < 760, d = document.getElementById('drives').getBoundingClientRect(), n = document.getElementById('nav-settings').getBoundingClientRect(); return p.top >= 0 && p.bottom <= innerHeight && p.height >= 100 && n.bottom <= innerHeight && document.getElementById('transfers').scrollWidth <= Math.ceil(p.width) && (narrow ? p.left >= s && p.right <= innerWidth : p.right <= s && d.height >= 40 && d.bottom <= document.getElementById('status').getBoundingClientRect().top)`); assert(at, `the list fits ${width}x${height}`); await shot(`20-popup-${width}-${t}`); await away(); }
    }
    await js(`document.documentElement.dataset.theme=arguments[0]`, theme); await wd('POST', `/session/${id}/window/rect`, { width: 1280, height: 760 });
  });
  await check('10,000 files stay quick, with few rows drawn', async () => {
    const t = Date.now(); await click('Large folder', 2); await until('the list', async () => (await heading()) === 'Large folder' && (await names()).length); const took = Date.now() - t;
    await type(KEY.end); await until('the last file', async () => (await names()).includes('Photo 10000.jpg'));
    const slowest = await wd('POST', `/session/${id}/execute/async`, { args: [], script: `const done=arguments[0],l=document.getElementById('list');let n=0,last=performance.now(),worst=0;const f=t=>{worst=Math.max(worst,t-last);last=t;l.scrollTop=n*4000;++n<100?requestAnimationFrame(f):done(worst)};requestAnimationFrame(t=>{last=t;requestAnimationFrame(f)})` });
    const drawn = (await names()).length; console.log(`      listed in ${took} ms, ${drawn} rows drawn, slowest scroll frame ${Math.round(slowest)} ms`);
    assert(drawn < 40); assert(slowest < 100, `${slowest} ms`); await press('#back'); await says('back', heading, /demo/i);
  });
  await check('light and dark, and a narrow window', async () => {
    await press('#nav-settings'); await says('settings', main, /gdrive-broken.service/);
    for (const t of ['light', 'dark']) { await js(`document.querySelector('[value=${t}]').click()`); assert.equal(await js(`return document.documentElement.dataset.theme`), t); if (t === 'light') { await press('#back'); await until('rows', async () => (await names()).length); await click('Report 2.pdf'); await upload('Report 2.pdf', /Nothing waiting|On Google/); await shot('6-light'); await press('#nav-settings'); } }
    await press('#back'); await wd('POST', `/session/${id}/window/rect`, { width: 640, height: 600 }); await sleep(500); await until('the upload column', async () => (await row('Film.mp4')).up); assert.equal(await js(`return document.getElementById('panel').offsetWidth`), 0);
    assert.equal(await js(`return document.documentElement.scrollWidth > innerWidth`), false); await shot('7-narrow'); await wd('POST', `/session/${id}/window/rect`, { width: 1280, height: 760 });
  });
  await check('a drive that is lost never looks empty, and comes back by itself', async () => {
    await end(mountedBy); execFileSync('fusermount3', ['-uz', at('Demo Drive')]);
    await says('the message', main, /can’t be reached[\s\S]*doesn’t mean the folder is empty/); await says('the box', tray, /Can’t check uploads/); await shot('8-disconnected');
    mountedBy = await rclone(); await until('the files are back', async () => (await names()).includes('Film.mp4'), 15000);
  });
  await check('names are shown as text, never run as part of the page', async () => { await click('Documents', 2); await until('rows', async () => (await names()).length === 2); assert.equal(await js(`return document.querySelectorAll('#rows b').length`), 0); });
  await check('it refuses to exit during a download, and closing it leaves no unfinished copy', async () => {
    const call = method => { try { execFileSync('busctl', [`--address=${bus}`, 'call', 'io.github.shinkukira21.SKDrive', '/io/github/shinkukira21/SKDrive', 'io.github.shinkukira21.SKDrive', method], { stdio: 'pipe' }); return ''; } catch (e) { return String(e.stderr); } };
    const parts = () => readdirSync(at('home/Desktop')).filter(n => n.endsWith('.part')), alive = () => { try { execFileSync('busctl', [`--address=${bus}`, 'status', 'io.github.shinkukira21.SKDrive'], { stdio: 'pipe' }); return true; } catch { return false; } };
    await press('#back'); await until('rows', () => row('Documents')); put('Slow 2.bin', 20e6); await until('it is listed', async () => { await key('F5'); return row('Slow 2.bin'); });
    await click('Slow 2.bin'); await key('d', { ctrlKey: true }); await upload('Slow 2.bin', /Downloading \d+%/); assert.equal(parts().length, 1); assert.match(call('Quit'), /still running/); await sleep(300); await upload('Slow 2.bin', /Downloading \d+%/);
    assert.equal(call('PressClose'), ''); await until('it closed', () => !alive()); assert.deepEqual(parts(), []); id = null;
  });
} catch (e) { checks.push('setup'); console.log(`FAIL  ${e.stack}`); for (const p of running) if (p.log) console.log(`--- ${p.spawnfile}\n${p.log.slice(-600)}`); }
finally { await tidy(); }
console.log(checks.length ? `\n${checks.length} failed` : '\nall passed'); process.exit(checks.length ? 1 : 0);
