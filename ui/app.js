// The SKDrive window: drives, browsing, the upload column, the details panel and Transfers.
// What it does is described in docs/feats/interface/design-interface.md.
import { Picture, sorted, size, time } from './states.js';

const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const $ = id => document.getElementById(id);
const esc = s => String(s).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const icon = (name, classes = '', fill) => `<i class="${fill ? 'ph-fill' : 'ph'} ph-${name} ${classes}" aria-hidden="true"></i>`;
const plural = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
const join = (folder, name) => folder ? `${folder}/${name}` : name;
const parent = path => path.slice(0, Math.max(0, path.lastIndexOf('/')));
const base = path => path.slice(path.lastIndexOf('/') + 1);
const day = ms => {
  const d = new Date(ms), now = new Date(), days = Math.round((new Date(now).setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
  if (!ms) return '';
  return days === 0 ? 'Today' : days === 1 ? 'Yesterday' : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short', ...(d.getFullYear() !== now.getFullYear() && { year: 'numeric' }) });
};

const TYPES = [
  [/\.(jpe?g|png|gif|webp|svg|heic|bmp|tiff?)$/i, 'file-image', 'text-emerald-600 dark:text-emerald-400', 'Image'],
  [/\.(mp4|mov|mkv|webm|avi)$/i, 'file-video', 'text-fuchsia-600 dark:text-fuchsia-400', 'Video'],
  [/\.(mp3|flac|wav|ogg|m4a|opus)$/i, 'file-audio', 'text-violet-600 dark:text-violet-400', 'Audio'],
  [/\.pdf$/i, 'file-pdf', 'text-red-600 dark:text-red-400', 'PDF document'],
  [/\.(zip|7z|rar|tar|gz|xz|zst)$/i, 'file-zip', 'text-amber-600 dark:text-amber-400', 'Archive'],
  [/\.(ods|xlsx?|csv)$/i, 'file-xls', 'text-green-600 dark:text-green-400', 'Spreadsheet'],
  [/\.(odp|pptx?)$/i, 'file-ppt', 'text-orange-600 dark:text-orange-400', 'Presentation'],
  [/\.(odt|docx?|rtf)$/i, 'file-doc', 'text-blue-600 dark:text-blue-400', 'Document'],
  [/\.(html?|css|jsx?|tsx?|rs|py|sh|c|cpp|h|java|go|json|toml|ya?ml)$/i, 'file-code', 'text-sky-600 dark:text-sky-400', 'Code'],
  [/\.(txt|md|log)$/i, 'file-text', 'text-mute', 'Text file'],
];
const FOLDER = [0, 'folder', 'text-[#4d8df0]', 'Folder'], FILE = [0, 'file', 'text-mute', 'File'];
const typeOf = i => i.dir ? FOLDER : TYPES.find(t => t[0].test(i.name)) || FILE;

/* ---------- state ---------- */
const picture = new Picture();
let drives = [], problems = [], found = false, hasCode = false;
let place = { view: 'files', drive: null, path: '' }, back = [], forward = [];
let folder = { is: 'loading', items: [] }, visit = 0, refreshing = false;
let google = { is: 'asking', missing: [], at: 0 }, asking = false; // what Google says the open folder has
let query = '', sort = ['name', false], shown = null; // `shown` is the sorted, filtered list
let selected = new Set, cursor = null, anchor = null, panelOpen = innerWidth > 860, nextId = 0;
const opening = new Map; // drive and path -> what is happening

const driveNow = () => drives.find(d => d.id === place.drive);
/** Shared with me holds other people's files, so nothing in it can be changed or kept. */
const onlyRead = () => !!driveNow()?.shared;
const driveIcon = d => d?.shared ? 'users' : 'google-drive-logo';
const pathOf = i => join(place.path, i.name);
const keyOf = (drive, path) => `${drive}\n${path}`;
const stateOf = i => i.dir ? picture.folder(place.drive, pathOf(i), i.listedAt) : picture.file(place.drive, pathOf(i), i.listedAt);
const storageOf = i => picture.storage(place.drive, pathOf(i), i.dir);
const rows = () => shown ??= sorted(folder.items.filter(i => i.name.toLowerCase().includes(query.toLowerCase())), ...sort, stateOf, storageOf);

/* ---------- words for each state ---------- */
const troubleText = (t, what, failed = 'couldn’t be opened') => ({
  disconnected: `${what} can’t be reached. The drive is disconnected`,
  slow: `The drive isn’t answering. Try again in a moment`,
  missing: `${what} isn’t there any more`,
  stopped: `Download stopped`,
  no_room: `Not enough space on this PC to download ${what}. It needs ${size(t?.detail?.needed || 0)}, and ${size(t?.detail?.free || 0)} is free`,
  no_chooser: `${what} wasn’t opened. The list of apps couldn’t be shown`,
  no_code: `VS Code couldn’t open ${what}`,
  no_folders: 'The list of folders couldn’t be shown',
  name_taken: `That name is already used in this folder. ${what} wasn’t renamed`,
  bad_name: 'A name can’t be empty, contain a slash or be too long',
  shortcut: `${what} wasn’t deleted. ${base(String(t?.detail || '')) === what ? 'It is' : `Inside it, ${base(String(t?.detail || ''))} is`} a shortcut to a folder kept somewhere else, and deleting it here would delete the real files. Remove the shortcut on Google’s website`,
  unchecked: `${what} wasn’t deleted. SKDrive couldn’t ask Google whether it holds shortcuts to other folders. Try again in a moment`,
  partly: `${what} was only partly deleted. ${t?.detail || ''}`,
  no_background: 'Storage choices need SKDrive’s background program, and it isn’t running. Nothing was changed',
  read_only: `${what} wasn’t changed. Shared with me is only for looking, opening and downloading`,
  in_cloud: 'Choose a folder on this PC. Downloads can’t go into a cloud drive',
})[t?.kind] || `${what} ${failed}. ${t?.detail || t || ''}`;

function cell(i) {
  const say = (name, colour, text) => `<span class="flex items-center gap-1.5 ${colour}">${icon(name, 'text-base')}<span class="truncate tabular-nums">${text}</span></span>`;
  const busy = opening.get(keyOf(place.drive, pathOf(i)));
  if (busy) return say(busy.percent === null ? busy.icon || 'arrow-square-out' : 'cloud-arrow-down', 'font-medium text-accent', busy.percent === null ? busy.text || 'Opening' : `Downloading ${busy.percent}%`);
  const s = stateOf(i);
  switch (s.is) {
    case 'some': return say('cloud-arrow-up', 'font-medium text-warn', `${s.waiting.toLocaleString()} not on Google`);
    case 'waiting': return say('clock', 'font-medium text-warn', 'Waiting');
    case 'retrying': return say('warning-circle', 'font-medium text-warn', 'Failed, will retry');
    case 'uploading': return say('cloud-arrow-up', 'font-medium text-accent', s.percent === null ? 'Uploading' : `Uploading ${s.percent}%`);
    case 'finishing': return say('cloud-arrow-up', 'font-medium text-accent', 'Finishing');
    case 'on_google': return say('cloud-check', 'text-mute', 'On Google');
    case 'nothing': return say('cloud', 'text-mute', 'Nothing waiting');
    case 'checking': return '<span class="text-mute">Checking</span>';
    default: return say('question', 'text-mute', 'Unknown');
  }
}

/* ---------- storage choices ---------- */
// The order, the words for the menu and the list, and what each one does.
const POLICIES = [
  ['keep', 'hard-drives', 'Always on PC', 'Always on PC', 'Opens without the internet'],
  ['thirty', 'calendar-blank', 'Keep on PC for 30 days', 'Keep for 30 days', 'Until nobody has opened it for 30 days'],
  ['auto', 'cloud-arrow-down', 'Automatic', 'Automatic', 'On this PC while in use'],
  ['cloud', 'cloud', 'Cloud only', 'Cloud only', 'Downloads when opened'],
];
const policyOf = id => POLICIES.find(p => p[0] === id);
function storageCell(i) {
  const s = storageOf(i), p = policyOf(s.policy);
  if (!p) return '<span class="text-mute">Unknown</span>';
  const [text, colour, pic] = {
    unavailable: ['Unavailable', 'text-warn', 'warning-circle'],
    no_room: ['No room to keep', 'text-warn', 'warning-circle'],
    cant_keep: ['Can’t be kept', 'text-mute', 'cloud'],
    downloading: ['Downloading', 'text-accent', 'cloud-arrow-down'],
    sending: ['Sending your edit', 'text-accent', 'cloud-arrow-up'],
    soon: ['Keeping soon', 'text-mute', 'clock'],
    clearing: [`${p[3]} soon`, 'text-mute', 'clock'],
    cleared: ['Cloud only', 'text-mute', 'cloud'],
    pending: [`${(s.pending || 0).toLocaleString()} still to do`, 'text-mute', 'clock'],
    after_upload: [s.policy === 'cloud' ? 'Cloud only after upload' : 'Kept after upload', 'text-mute', 'clock'],
  }[s.is] || [p[3], 'text-mute', p[1]];
  return `<span class="flex items-center gap-1.5 ${colour}" title="${text}">${icon(pic, 'text-base')}<span class="truncate">${text}</span></span>`;
}
/** Why a choice hasn't taken effect yet, for the details panel. */
function storageNote(s, dir) {
  if (s.is === 'no_room') return `There isn’t enough room to keep ${dir ? 'everything here' : 'it'}. It needs ${size(s.needed)}, and ${size(s.free)} can be used. SKDrive leaves 20 GB free.`;
  return { unavailable: 'The drive that holds the kept files isn’t connected.', cant_keep: 'Google documents have no ordinary file to keep.', downloading: 'Downloading the copy now.', sending: 'Sending your edit to Google.', soon: 'The copy isn’t on this PC yet.',
    clearing: 'A copy is still on this PC. It goes once it’s safe.', cleared: 'Not opened for 30 days. Open it to keep it again.', after_upload: s.policy === 'cloud' ? 'The upload finishes first. Then the copy goes.' : 'It’s kept once the upload finishes.', pending: `${plural(s.pending || 0, 'file')} still to do.` }[s.is] || '';
}
const measured = new Map; let measuring = 0; // what folders hold, so the cost of Cloud only is seen before it is chosen
/** How much downloading some items again would take, or '' until that is known. */
function costOf(items) {
  const drive = place.drive, bytes = i => i.dir ? measured.get(keyOf(drive, pathOf(i))) : i.size, all = items.map(bytes);
  if (all.includes(undefined)) {
    clearTimeout(measuring);
    // The wait skips folders that are only being passed on the way to another.
    measuring = setTimeout(async () => {
      for (const i of items.filter(i => bytes(i) === undefined)) {
        const key = keyOf(drive, pathOf(i));
        measured.set(key, await invoke('measure', { drive, paths: [pathOf(i)] }).catch(() => null));
        setTimeout(() => measured.delete(key), 60000);
      }
      drawPanel(); fillCost();
    }, 400);
    return '';
  }
  if (all.includes(null)) return '';
  const total = all.reduce((a, b) => a + b, 0), speed = picture.place?.speed;
  return total ? `${size(total)} to download again${speed ? `, ${time(total / speed)}` : ''}` : '';
}
/** The choice that all of these have, if they share one. */
const sharedPolicy = items => { const all = new Set(items.map(i => storageOf(i).policy)); return all.size === 1 ? [...all][0] : null; };
async function choosePolicy(items, policy) {
  const drive = place.drive, what = items.length === 1 ? items[0].name : plural(items.length, 'item');
  try {
    const before = await invoke('choose', { drive, items: items.map(i => [pathOf(i), policy]) });
    const undo = async () => { try { await invoke('choose', { drive, items: before }); toast(`${what}: put back as it was`); } catch (t) { toast(troubleText(t, what)); } };
    toast(`${what}: ${policyOf(policy)[2]}`, undo);
  } catch (t) { toast(troubleText(t, what, 'couldn’t be changed')); }
}
function policyBox(items) {
  const now = sharedPolicy(items), one = items.length === 1 && storageOf(items[0]), why = one ? storageNote(one, items[0].dir) : '';
  if (picture.link !== 'on') return '<h3 class="font-semibold">Where to keep</h3><p class="mt-1 text-mute">Storage choices can’t be shown or changed while the background program is off.</p>';
  const cost = costOf(items);
  return `<h3 id="policy-label" class="font-semibold">Where to keep</h3>${one?.from ? `<p class="mt-0.5 text-mute">Follows the folder ${esc(base(one.from))}</p>` : ''}
    <div role="radiogroup" aria-labelledby="policy-label" class="-mx-2 mt-2">${POLICIES.map(([id, , name, , about]) => `<button role="radio" aria-checked="${now === id}" data-act="policy-${id}" class="menu-item items-start aria-checked:bg-sel">${icon(now === id ? 'check-circle' : 'circle', `mt-px text-lg ${now === id ? 'text-accent' : 'text-mute'}`, now === id)}<span class="min-w-0 flex-1"><span class="block font-medium">${name}</span><span class="block text-xs text-mute">${id === 'cloud' && cost ? cost : about}</span></span></button>`).join('')}</div>${why ? `<p class="mt-2 ${['no_room', 'unavailable'].includes(one.is) ? 'text-warn' : 'text-mute'}">${why}</p>` : ''}`;
}

const bar = (percent, more = '') => `<span class="block overflow-hidden rounded-full bg-line ${more}"><span class="block h-full rounded-full bg-accent" style="width:${percent}%"></span></span>`;
function statusBox(items) {
  const box = (name, colour, title, text, more = '') => `<div class="flex gap-3">${icon(name, `mt-0.5 text-2xl ${colour}`, true)}<div class="min-w-0 flex-1"><p class="text-[15px] font-semibold">${title}</p><p class="mt-0.5 text-mute">${text}</p>${more}</div></div>`;
  if (onlyRead()) return box('users', 'text-accent', 'Shared with you', 'You can look, open and download here. To change something, use Google’s website.');
  const here = !items.length;
  const states = here ? [picture.folder(place.drive, place.path, folder.listedAt)] : items.map(stateOf);
  const has = is => states.filter(s => s.is === is), one = states.length === 1 && states[0], file = one && !here && !items[0].dir;
  if (picture.link !== 'on' && picture.link !== 'connecting') return box('cloud-slash', 'text-mute', 'Upload status can’t be checked', 'Keep the originals until it can.');
  if (driveUnread()) return box('cloud-slash', 'text-mute', 'Upload status can’t be checked', 'SKDrive can’t read what is waiting on this drive. Keep the originals.');
  if (one?.is === 'uploading') return box('cloud-arrow-up', 'text-accent', one.percent === null ? 'Uploading' : `Uploading, ${one.percent}%`,
    `Keep the original.${one.left === null ? '' : ` ${time(one.left)[0].toUpperCase()}${time(one.left).slice(1)} left.`}`, one.percent === null ? '' : bar(one.percent, 'mt-2.5 h-1.5'));
  if (one?.is === 'retrying') return box('warning', 'text-warn', `The upload failed ${one.tries === 1 ? 'once' : `${one.tries} times`}`, 'It will be tried again. It’s only on this PC, so keep the original.');
  if (one?.is === 'finishing') return box('cloud-arrow-up', 'text-accent', 'Finishing', 'SKDrive is making sure it uploaded. Keep the original for a few more seconds.');
  if (one?.is === 'waiting') return box('clock', 'text-warn', 'Waiting to upload', 'It’s only on this PC. Keep the original.');
  const waiting = states.reduce((n, s) => n + (s.is === 'some' ? s.waiting : ['waiting', 'uploading', 'finishing', 'retrying'].includes(s.is) ? 1 : 0), 0);
  if (waiting) return box('cloud-arrow-up', 'text-warn', `${plural(waiting, 'file')} not on Google yet`, 'Keep the originals.');
  if (has('unknown').length) return box('question', 'text-mute', 'Upload status unknown', file ? 'SKDrive can’t confirm it uploaded. Keep the original.' : 'SKDrive can’t confirm that everything here uploaded. Keep the originals.');
  if (has('checking').length) return box('clock', 'text-mute', 'Checking', 'This takes a few seconds.');
  if (has('nothing').length) return box('cloud', 'text-mute', 'Nothing waiting', file
    ? 'No upload is waiting for this file. SKDrive has no record of it uploading, so check it on Google before deleting an original.'
    : 'No upload is waiting here. SKDrive can’t confirm every file, so check on Google before deleting originals.');
  return box('cloud-check', 'text-good', 'On Google', file ? 'It’s safe to delete the original.' : 'All of these have uploaded. It’s safe to delete the originals.');
}
const driveUnread = () => picture.link === 'on' && picture.drives.get(place.drive)?.read === false;

/* ---------- going places ---------- */
function go(to, { record = true, select } = {}) {
  if (record) { back.push(place); forward = []; }
  place = { view: 'files', drive: place.drive, path: '', ...to };
  selected.clear(); cursor = anchor = null; query = $('search').value = ''; shown = null;
  folder = { is: 'loading', items: [] }; google = { is: 'asking', missing: [], at: 0 };
  draw();
  if (place.view === 'files') load(select);
}
const step = (from, to) => { if (!from.length) return; const next = from.pop(); to.push(place); go(next, { record: false }); };
const goUp = () => place.view === 'files' && place.path && go({ path: parent(place.path) }, { select: base(place.path) });

async function load(select) {
  const mine = ++visit, { drive, path } = place;
  if (!drive) return;
  try {
    const { items, checks: listedAt, kept_only: keptOnly } = await invoke('list', { drive, path });
    if (mine !== visit) return;
    folder = { is: 'ready', keptOnly, listedAt, items: items.map(i => ({ ...i, listedAt, id: ++nextId })) };
  } catch (trouble) {
    if (mine !== visit) return;
    folder = { is: 'trouble', trouble, items: [] };
  }
  shown = null;
  drawMain(); drawPanel();
  const it = select !== undefined && rows().find(i => i.name === select);
  if (it) { choose([it]); reveal(it); }
  if (document.activeElement === document.body) $('list')?.focus({ focusVisible: false });
  askSoon();
}

/* ---------- what Google has ---------- */
// The mounted folder can be minutes behind, so Google is asked too. This never changes a file or the mount.
let asker;
/** Waits a moment, so going quickly through folders doesn't ask about each one. */
const askSoon = () => { clearTimeout(asker); asker = setTimeout(askGoogle, 400); };
const canAsk = () => !document.hidden && place.view === 'files' && folder.is === 'ready' && !folder.keptOnly;
async function askGoogle() {
  if (asking || !canAsk()) return;
  const mine = visit, { drive, path } = place;
  let said;
  asking = true;
  try { said = await invoke('on_google', { drive, path }); } catch { said = { is: 'failed' }; }
  asking = false;
  if (mine !== visit) return askSoon();
  google = { is: said.is, missing: said.missing || [], at: Date.now() };
  drawGoogle(); drawPanel();
}
/** Those not listed yet. One that has arrived since is an ordinary row. */
const notHere = () => { const have = new Set(folder.items.map(i => i.name)); return google.missing.filter(m => !have.has(m.name)); };
const NAMES = 5;
function googleNames(missing) {
  const names = [...missing].sort((a, b) => b.dir - a.dir || a.name.localeCompare(b.name, undefined, { numeric: true }));
  return `<ul class="mt-1.5 max-h-40 overflow-auto text-left">${names.slice(0, NAMES).map(m => `<li class="flex min-w-0 items-center gap-2 py-0.5">${icon(m.dir ? 'folder' : 'file', 'shrink-0 text-mute', true)}<span class="truncate" title="${esc(m.name)}">${esc(m.name)}</span></li>`).join('')}${names.length > NAMES ? `<li class="py-0.5 text-mute">And ${(names.length - NAMES).toLocaleString()} more</li>` : ''}</ul>`;
}
/** An empty list is only called an empty folder once Google agrees. */
function emptyNote() {
  const missing = notHere();
  if (missing.length) return note('cloud-arrow-down', `${plural(missing.length, 'item')} on Google, not on this PC yet`, `${missing.length === 1 ? 'It opens' : 'They open'} from here once this drive catches up, usually within 5 minutes.`, googleNames(missing));
  return google.is === 'compared' ? note('folder-open', 'This folder is empty', !onlyRead() ? 'Copy files into it and they show here with their upload status.' : place.path ? 'Nobody has put anything in it yet.' : 'What other people share with you shows here.')
    : google.is === 'asking' ? note('cloud', 'Checking Google…', 'Nothing shows on this PC yet.')
    : google.is === 'failed' ? note('cloud-slash', 'Nothing to show', 'Google couldn’t be asked just now, so this may be out of date. It doesn’t mean the folder is empty.')
    : note('folder-open', 'Nothing to show', 'Files added on Google’s website or another device can take a few minutes to appear.');
}
function drawGoogle() {
  if (place.view !== 'files' || folder.is !== 'ready' || folder.keptOnly) return;
  if (!folder.items.length) { if (!query) drawMain(); return; }
  const g = $('google'), missing = notHere();
  if (!g) return;
  const html = missing.length ? `<div class="border-b border-line bg-raised px-6 py-2.5"><p class="flex gap-2.5">${icon('cloud-arrow-down', 'mt-px shrink-0 text-lg text-accent')}<span><strong class="font-medium">${plural(missing.length, 'item')} on Google, not on this PC yet.</strong> <span class="text-mute">${missing.length === 1 ? 'It shows' : 'They show'} in the list once this drive catches up, usually within 5 minutes.</span></span></p><div class="pl-7">${googleNames(missing)}</div></div>`
    : google.is === 'failed' ? `<p class="flex gap-2.5 border-b border-line bg-raised px-6 py-2 text-mute">${icon('cloud-slash', 'mt-px shrink-0 text-lg')}<span>Google couldn’t be asked just now. Recent changes made elsewhere may be missing.</span></p>` : '';
  if (g.dataset.now !== html) { g.innerHTML = html; g.dataset.now = html; drawRows(); }
}

/** Lists the open folder again without disturbing anything unless something changed. */
async function refresh() {
  if (refreshing || document.hidden || place.view !== 'files' || !['ready', 'trouble'].includes(folder.is)) return;
  const mine = visit, { drive, path } = place;
  refreshing = true;
  try {
    const { items, checks: listedAt, kept_only: keptOnly } = await invoke('list', { drive, path });
    if (mine !== visit) return;
    const known = new Map(folder.items.map(i => [i.name, i]));
    const same = (a, b) => a && a.dir === b.dir && a.size === b.size && a.modified === b.modified;
    if (folder.is === 'ready' && folder.keptOnly === keptOnly && items.length === folder.items.length && items.every(i => same(known.get(i.name), i))) return;
    // A changed file is as good as new: a scan from before the change says nothing about it.
    const next = items.map(i => { const k = known.get(i.name); return same(k, i) ? k : { ...i, listedAt, id: k?.id ?? ++nextId }; });
    const now = new Map(next.map(i => [i.id, i])), keep = i => i && now.get(i.id) || null;
    selected = new Set([...selected].map(keep).filter(Boolean)); cursor = keep(cursor); anchor = keep(anchor);
    const top = $('list')?.scrollTop || 0, focused = document.activeElement?.id === 'list';
    folder = { is: 'ready', keptOnly, listedAt, items: next }; shown = null;
    drawMain(); drawPanel();
    if ($('list')) { $('list').scrollTop = top; if (focused) $('list').focus({ focusVisible: false }); }
  } catch (trouble) {
    // A slow answer leaves the last good list. Anything else means it can no longer be trusted.
    if (mine === visit && trouble?.kind !== 'slow' && trouble?.kind !== folder.trouble?.kind) { folder = { is: 'trouble', trouble, items: [] }; shown = null; selected.clear(); cursor = null; drawMain(); drawPanel(); }
  } finally { refreshing = false; }
}

const refreshAll = () => { refresh(); askSoon(); };

async function findDrives() {
  try {
    const before = JSON.stringify([drives, problems, found, hasCode]);
    ({ drives, problems, code: hasCode } = await invoke('drives')); found = true;
    if (JSON.stringify([drives, problems, found, hasCode]) === before) return;
  } catch (e) { found = true; problems = [{ service: 'SKDrive', reason: e?.detail || 'can’t look for drives' }]; }
  if (place.view === 'files' && !driveNow()) {
    const first = drives.find(d => d.connected) || drives[0];
    if (first) return go({ drive: first.id }, { record: false });
    drawMain();
  }
  drawFrame();
  if (place.view === 'settings') drawSettings();
  else refresh();
}

/* ---------- frame ---------- */
function draw() { drawFrame(); drawMain(); drawPanel(); }
function drawFrame() {
  const files = place.view === 'files', d = driveNow();
  $('drives').innerHTML = drives.map(d => `<button class="nav" data-drive="${esc(d.id)}" title="${esc(d.label)}${d.connected ? '' : ': disconnected'}" ${files && d.id === place.drive ? 'aria-current="page"' : ''}>${icon(d.connected ? driveIcon(d) : 'cloud-slash', 'text-lg')}<span class="min-w-0 max-[760px]:sr-only"><span class="block truncate">${esc(d.label)}</span>${d.connected ? '' : '<span class="block text-xs font-normal text-bad">Disconnected</span>'}</span></button>`).join('')
    + (problems.length ? `<button class="nav" data-problems title="Drives SKDrive can’t use">${icon('warning', 'text-lg text-warn')}<span class="max-[760px]:sr-only">${plural(problems.length, 'drive')} can’t be used</span></button>` : '');
  $('nav-settings').toggleAttribute('aria-current', false);
  if (place.view === 'settings') $('nav-settings').setAttribute('aria-current', 'page');
  $('back').disabled = !back.length; $('forward').disabled = !forward.length; $('up').disabled = !files || !place.path;
  for (const id of ['searchbox', 'details']) $(id).classList.toggle('hidden!', !files);
  const parts = place.path ? place.path.split('/') : [], crumbs = [[d?.label || 'SKDrive', ''], ...parts.map((p, i) => [p, parts.slice(0, i + 1).join('/')])];
  $('crumb').innerHTML = !files ? `<h1 class="px-1.5 font-semibold">${place.view === 'transfers' ? 'Transfers' : 'Settings'}</h1>`
    : crumbs.map(([name, path], i) => i === crumbs.length - 1 ? `<h1 class="truncate px-1.5 font-semibold">${esc(name)}</h1>` : `<button class="min-w-0 truncate rounded-md px-1.5 py-1 text-mute hover:bg-hover hover:text-ink" data-path="${esc(path)}">${esc(name)}</button>${icon('caret-right', 'shrink-0 text-xs text-mute')}`).join('');
  drawTray();
}

const linkText = () => ({
  connecting: ['Checking uploads', 'This takes a few seconds'],
  not_running: ['Upload status is off', 'Click to turn it on'],
  other_version: ['Restart SKDrive', 'It was updated while open'],
})[picture.link] || ['Can’t check uploads', 'Keep the originals. Trying again'];
/** Files being downloaded in this window, to open them or to keep a copy. Only these can be stopped here. */
const ownDownloads = () => [...opening].filter(([, o]) => o.percent !== null || o.saving).map(([key, o]) => { const cut = key.indexOf('\n'); return { drive: key.slice(0, cut), path: key.slice(cut + 1), size: o.size, down: o }; });
/** Those, and what other apps are reading from the drives. */
const downloads = () => { const own = ownDownloads(); return [...own, ...picture.downloads().now.filter(n => !own.some(o => o.drive === n.drive && o.path === n.path)).map(n => ({ ...n, down: { percent: n.percent, other: true } }))]; };
/** The status button: gold while something is moving, and clear while idle. */
function drawTray() {
  const t = picture.transfers(), down = downloads().length, on = picture.link === 'on', blind = !on || (t.unread > 0 && t.unread === picture.drives.size);
  const busy = t.count + down > 0, [off, why] = on ? ['Can’t check uploads', 'Keep the originals for now'] : linkText();
  const title = t.uploading.length && down ? 'Uploading and downloading…' : t.uploading.length ? 'Uploading…' : down ? 'Downloading…' : t.finishing.length && !t.waiting.length ? 'Finishing…' : t.count ? 'Waiting to upload…' : blind ? off : 'Idle';
  const text = t.count ? `${plural(t.count, 'file')} not on Google yet` : blind ? busy ? off : why : 'No uploads waiting';
  const gaps = blind ? '' : [t.unread && `${plural(t.unread, 'drive')} can’t be checked`, t.unknown.length && `${plural(t.unknown.length, 'file')} unknown`].filter(Boolean).join(', ');
  const counts = [t.uploading.length && `${t.uploading.length} uploading`, t.finishing.length && `${t.finishing.length} finishing`, t.waiting.length && `${t.waiting.length} waiting`, down && `${down} downloading`].filter(Boolean).join(', ');
  const open = $('transfers').dataset.open === 'true', size = `${open ? 'size-12' : 'size-32 [@media(max-height:620px)]:size-20'} shrink-0 max-[760px]:size-7!`, dull = blind ? 'opacity-50 grayscale' : '';
  const bird = busy ? `<img src="phoenix-busy.svg" alt="" class="${size}">` : `<img src="phoenix-idle-light.svg" alt="" class="${size} ${dull} dark:hidden"><img src="phoenix-idle-dark.svg" alt="" class="${size} ${dull} hidden dark:block">`;
  const quiet = busy ? '' : 'text-mute';
  const html = `<span class="flex items-center gap-2.5 ${open ? 'text-left max-[760px]:flex-col' : 'flex-col text-center'} max-[760px]:gap-0.5">${bird}<span class="hidden text-xs font-medium tabular-nums max-[760px]:block">${t.count + down || ''}</span><span class="min-w-0 max-[760px]:hidden"><span class="block text-[15px] font-semibold ${blind && !busy ? 'text-warn' : ''}">${title}</span><span class="block text-xs ${quiet}">${text}</span>${gaps && `<span class="block text-xs ${quiet}">${gaps}</span>`}</span></span>
    ${busy ? `<span class="block max-[760px]:hidden">${t.count ? `<span class="mt-2.5 block h-1 overflow-hidden rounded-full bg-[#141c3c]/25"><span class="block h-full rounded-full bg-[#141c3c]" style="width:${t.total ? t.sent / t.total * 100 : 0}%"></span></span>` : ''}<span class="mt-1.5 block text-center text-xs">${counts}</span></span>` : ''}`;
  const b = $('tray');
  if (b.dataset.now !== html) { b.innerHTML = html; b.dataset.now = html; }
  $('status').dataset.busy = busy;
  if (place.view === 'transfers') b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  b.setAttribute('aria-label', `Transfers: ${title} ${text}`); b.title = 'Open Transfers';
}

/* ---------- file list ---------- */
const note = (name, title, text, more = '') => `<div class="grid flex-1 place-content-center justify-items-center gap-1.5 p-8 text-center">${icon(name, 'mb-1 text-4xl text-mute')}<p class="text-[15px] font-semibold">${title}</p><p class="max-w-xs text-mute">${text}</p>${more}</div>`;
const ROW = 44, PAD = 6;
function drawMain() {
  if (place.view === 'transfers') return drawTransfersView();
  if (place.view === 'settings') return drawSettings();
  const m = $('main'), name = esc(driveNow()?.label || 'The drive');
  if (!place.drive) { m.innerHTML = !found ? '' : problems.length ? note('warning', `${plural(problems.length, 'drive')} can’t be used`, 'SKDrive can’t show the files or check uploads. Keep the originals.', '<button class="btn mt-3" data-why>See why</button>') : note('google-drive-logo', 'No drives found', 'SKDrive shows Google Drive folders that are mounted on this PC with rclone.'); return; }
  if (folder.is === 'loading') {
    m.innerHTML = '<div class="loading space-y-1 p-3 pt-11" role="status" aria-label="Loading folder"></div>';
    const mine = visit; // A folder that opens at once shouldn't flash grey bars.
    setTimeout(() => { const l = m.querySelector('.loading'); if (l && mine <= visit) l.innerHTML = '<div class="flex h-10 animate-pulse items-center gap-3 px-3 motion-reduce:animate-none"><span class="size-6 rounded-md bg-hover"></span><span class="h-3 w-40 rounded bg-hover"></span></div>'.repeat(6); }, 200);
    return;
  }
  if (folder.is === 'trouble') {
    const kind = folder.trouble?.kind, again = '<button id="again" class="btn mt-3">Try again</button>';
    m.innerHTML = kind === 'disconnected' ? note('cloud-slash', `${name} can’t be reached`, 'This doesn’t mean the folder is empty. Its files show again once the drive reconnects.', again)
      : kind === 'slow' ? note('clock', `${name} isn’t answering`, 'This doesn’t mean the folder is empty. The drive may be busy, or the internet slow.', again)
      : kind === 'missing' ? note('folder-open', 'This folder isn’t there any more', 'It may have been renamed, moved or deleted.', again)
      : note('warning', 'This folder can’t be read', `This doesn’t mean it is empty. ${esc(folder.trouble?.detail || folder.trouble || '')}`, again);
    $('again').onclick = () => go({ path: place.path }, { record: false });
    return;
  }
  const list = rows();
  if (!list.length) { m.innerHTML = query ? note('magnifying-glass', `Nothing here matches “${esc(query)}”`, 'Search looks in this folder only, not in the folders inside it.') : emptyNote(); return; }
  const head = (key, text, more = '') => { const on = sort[0] === key; return `<button data-sort="${key}" aria-label="Sort by ${text}${on ? `, now ${sort[1] ? 'descending' : 'ascending'}` : ''}" class="${more} rounded text-left hover:text-ink ${on ? 'text-ink' : ''}">${text}${on ? icon(sort[1] ? 'caret-down' : 'caret-up', 'ml-1 text-[10px]') : ''}</button>`; };
  m.innerHTML = `${folder.keptOnly ? `<p role="status" class="flex shrink-0 gap-2.5 border-b border-line bg-raised px-6 py-2.5 text-warn">${icon('cloud-slash', 'mt-px text-lg')}<span>${name} can’t be reached, so this shows only what is kept on this PC. You can open and edit these files.</span></p>` : ''}<div class="cols h-10 shrink-0 border-b border-line px-6 text-xs text-mute">${head('name', 'Name')}${head('status', 'Upload')}${head('storage', 'Storage', 'c-keep')}${head('size', 'Size', 'c-size')}${head('modified', 'Modified', 'c-date')}<span></span></div>
    <div id="google" role="status" class="shrink-0"></div><div id="list" tabindex="0" role="listbox" aria-multiselectable="true" aria-label="${esc(place.path ? base(place.path) : driveNow()?.label)}" class="group min-h-0 flex-1 overflow-auto px-3 outline-none"><div id="rows" class="relative" style="height:${list.length * ROW + PAD * 2}px"></div></div>`;
  drawGoogle();
  const l = $('list');
  l.onscroll = drawRows; l.onkeydown = listKeys;
  l.onfocus = () => { if (!cursor && l.matches(':focus-visible')) { cursor = rows()[0]; paint(); } };
  l.onclick = e => {
    if (pressed && e.detail) return;
    const i = hit(e);
    if (!i) return choose([]);
    if (e.target.closest('[data-more]')) { const b = e.target.closest('[data-more]').getBoundingClientRect(); return showActions(i, b.right, b.bottom); }
    if (e.target.closest('[data-pick]') || e.ctrlKey) { selected.has(i) ? selected.delete(i) : selected.add(i); cursor = anchor = i; return changed(); }
    e.shiftKey ? range(i) : choose([i]);
  };
  l.ondblclick = e => { const i = hit(e); if (i && !e.ctrlKey && !e.shiftKey && !e.target.closest('[data-pick],[data-more]')) open(i); };
  drawRows();
}
let pressed = 0; // the button that went down last: letting go of the right one can arrive as a left click
const hit = e => { const r = e.target.closest('[data-id]'); return r && rows().find(i => i.id == r.dataset.id); };
function choose(items) { selected = new Set(items); cursor = anchor = items.at(-1) || null; changed(); }
function range(to) { const l = rows(), a = Math.max(0, l.indexOf(anchor || to)), b = l.indexOf(to); selected = new Set(l.slice(Math.min(a, b), Math.max(a, b) + 1)); cursor = to; changed(); }
function changed() { paint(); drawPanel(); }
const rowClass = i => `cols group/row absolute inset-x-0 cursor-default rounded-lg px-3 select-none ${selected.has(i) ? 'bg-sel' : 'hover:bg-hover'} ${cursor === i ? 'group-focus-visible:ring-2 group-focus-visible:ring-accent group-focus-visible:ring-inset' : ''}`;
const pick = i => { const t = typeOf(i); return selected.has(i) ? icon('check-square', 'text-accent', true) : `<span class="contents group-hover/row:hidden">${icon(t[1], t[2], true)}</span><span class="hidden text-mute group-hover/row:contents">${icon('square')}</span>`; };
const markCursor = () => cursor ? $('list').setAttribute('aria-activedescendant', `row-${cursor.id}`) : $('list').removeAttribute('aria-activedescendant');
// Rows are updated in place. Replacing them between two clicks would lose the double-click.
function paint() {
  if (!$('list')) return;
  const by = new Map(rows().map(i => [String(i.id), i]));
  for (const e of $('rows').children) {
    const i = by.get(e.dataset.id), on = String(selected.has(i));
    if (!i) continue;
    e.className = rowClass(i);
    if (e.getAttribute('aria-selected') !== on) { e.setAttribute('aria-selected', on); e.querySelector('[data-pick]').innerHTML = pick(i); }
  }
  markCursor();
}
/** Only the rows in view exist, so 10,000 files cost no more than 20. */
function drawRows() {
  const l = $('list');
  if (!l) return;
  const all = rows(), from = Math.max(0, Math.floor(l.scrollTop / ROW) - 5), to = Math.min(all.length, from + Math.ceil(l.clientHeight / ROW) + 11);
  $('rows').innerHTML = all.slice(from, to).map((i, n) => `<div id="row-${i.id}" data-id="${i.id}" role="option" aria-selected="${selected.has(i)}" aria-posinset="${from + n + 1}" aria-setsize="${all.length}" style="top:${(from + n) * ROW + PAD}px;height:${ROW - 2}px" class="${rowClass(i)}">
      <span class="flex min-w-0 items-center gap-2.5"><button data-pick tabindex="-1" aria-label="Select ${esc(i.name)}" class="grid size-7 shrink-0 place-items-center text-2xl">${pick(i)}</button>${renaming?.id === i.id ? '<span data-rename class="min-w-0 flex-1"></span>' : `<span class="truncate" title="${esc(i.name)}">${esc(i.name)}</span>`}</span>
      <span data-up class="min-w-0">${cell(i)}</span><span data-keep class="c-keep min-w-0">${storageCell(i)}</span><span class="c-size text-mute tabular-nums">${i.dir ? '' : size(i.size)}</span><span class="c-date text-mute">${day(i.modified)}</span><button data-more tabindex="-1" aria-label="Actions for ${esc(i.name)}" class="grid size-7 place-items-center rounded-md text-lg text-mute opacity-0 group-hover/row:opacity-100 group-aria-selected/row:opacity-100 hover:bg-line hover:text-ink">${icon('dots-three')}</button></div>`).join('');
  keepRenaming();
  markCursor();
}
function drawCells() {
  if (!$('list')) return;
  const by = new Map(rows().map(i => [String(i.id), i]));
  for (const e of $('rows').children) { const i = by.get(e.dataset.id); if (i) for (const [at, html] of [['[data-up]', cell(i)], ['[data-keep]', storageCell(i)]]) { const c = e.querySelector(at); if (c.dataset.now !== html) { c.innerHTML = html; c.dataset.now = html; } } }
}
function reveal(i) {
  const l = $('list'), n = rows().indexOf(i);
  if (!l || n < 0) return;
  if (n * ROW < l.scrollTop) l.scrollTop = n * ROW;
  else if ((n + 1) * ROW + PAD * 2 > l.scrollTop + l.clientHeight) l.scrollTop = (n + 1) * ROW + PAD * 2 - l.clientHeight;
  drawRows();
}
function listKeys(e) {
  if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
    e.preventDefault();
    const i = selected.size === 1 ? [...selected][0] : cursor, r = i && $(`row-${i.id}`), b = (r || e.currentTarget).getBoundingClientRect();
    return showActions(r ? i : null, b.left + 48, r ? b.bottom : b.top + 16);
  }
  if (e.altKey || e.metaKey) return;
  const all = rows(), at = all.indexOf(cursor), page = Math.max(1, Math.floor(e.currentTarget.clientHeight / ROW) - 1);
  if (e.ctrlKey) {
    if (e.key === 'a') { e.preventDefault(); selected = new Set(all); changed(); }
    if (e.key === 'd') { e.preventDefault(); save([...selected]); }
    return;
  }
  const to = { ArrowDown: selected.size || at > 0 ? at + 1 : Math.max(at, 0), ArrowUp: Math.max(at, 1) - 1, Home: 0, End: all.length - 1, PageDown: at + page, PageUp: at - page }[e.key];
  if (to !== undefined) { const i = all[Math.max(0, Math.min(all.length - 1, to))]; reveal(i); e.shiftKey ? range(i) : choose([i]); }
  else if (e.key === 'Backspace') goUp();
  else if (e.key === 'Escape') choose([]);
  else if (e.key === ' ' && cursor) { selected.has(cursor) ? selected.delete(cursor) : selected.add(cursor); anchor = cursor; changed(); }
  else if (e.key === 'Enter' && selected.size === 1) open([...selected][0]);
  else if (e.key === 'Delete' && selected.size) askDelete([...selected]);
  else if (e.key === 'F2' && selected.size === 1) startRenaming([...selected][0]);
  else return;
  e.preventDefault();
}

/* ---------- opening ---------- */
async function open(i, how = 'default', what = i.name) {
  if (i.dir && how === 'default') return go({ path: pathOf(i) });
  const drive = place.drive, path = pathOf(i), key = keyOf(drive, path);
  if (opening.has(key)) return;
  opening.set(key, { percent: null, size: i.size }); shownOpening();
  try { await invoke('open_file', { drive, path, with: how }); }
  catch (t) { toast(troubleText(t, what)); }
  opening.delete(key); shownOpening();
}
/** The buttons in the details panel open things outside SKDrive. `what` is only for messages. */
async function openOutside(kind, path, what) {
  try { await invoke('open_outside', { drive: place.drive, path, kind, chosen: localStorage.getItem(`${kind}-app`) }); }
  catch (t) { toast(t?.kind === 'no_app' ? `No ${kind === 'terminal' ? 'terminal' : 'file explorer'} could be opened. You can choose one in Settings` : troubleText(t, what)); }
}
function shownOpening() { drawCells(); drawPanel(); drawTray(); drawLists(); }
listen('downloading', ({ payload: p }) => { const key = keyOf(p.drive, p.path); if (opening.has(key)) { opening.set(key, { ...opening.get(key), percent: p.percent }); shownOpening(); } });

/* ---------- downloading and renaming ---------- */
/** Lists the folder again after SKDrive changed something in it. */
async function relist(at, select) {
  const here = () => place.view === 'files' && place.drive === at.drive && place.path === at.path;
  while (refreshing) await new Promise(r => setTimeout(r, 50));
  if (here()) await refresh();
  const i = here() && select !== undefined && rows().find(r => r.name === select);
  if (i) { choose([i]); reveal(i); }
}
/** Copies items to the desktop, or to a folder picked in the system's own list. */
async function save(items, choose = false) {
  const drive = place.drive, paths = items.map(pathOf), keys = paths.map(p => keyOf(drive, p)), what = items.length === 1 ? items[0].name : plural(items.length, 'item');
  if (!items.length || keys.some(k => opening.has(k))) return;
  for (const [n, k] of keys.entries()) opening.set(k, { percent: null, size: items[n].size, text: choose ? 'Choosing a folder' : 'Preparing download', icon: 'download-simple', saving: !choose });
  shownOpening();
  try {
    const done = await invoke('download', { drive, paths, choose });
    if (done) {
      const { folder, names, online } = done, left = online ? `${plural(online, 'Google document')} can’t be downloaded from here. Use Google’s website for ${online === 1 ? 'it' : 'them'}` : '';
      const as = items.length === 1 && names[0] !== what ? ` as ${names[0]}` : '';
      toast([names.length ? `Downloaded ${items.length === 1 ? what : plural(names.length, 'item')} to ${folder}${as}` : '', left].filter(Boolean).join('. '));
    }
  } catch (t) { toast(troubleText(t, what, 'couldn’t be downloaded')); }
  for (const k of keys) opening.delete(k);
  shownOpening();
}

/* ---------- deleting ---------- */
/** Always asks first, and says what could be lost. */
function askDelete(items) {
  if (onlyRead()) return toast(troubleText({ kind: 'read_only' }, items.length === 1 ? items[0].name : plural(items.length, 'item')));
  const at = place, targets = items.filter(i => !opening.has(keyOf(at.drive, pathOf(i)))).map(i => ({ name: i.name, dir: i.dir, path: pathOf(i), is: stateOf(i).is }));
  if (!targets.length) return;
  const one = targets.length === 1 && targets[0], waiting = targets.filter(t => ['some', 'waiting', 'uploading', 'finishing', 'retrying'].includes(t.is)), unsure = targets.some(t => ['unknown', 'checking'].includes(t.is));
  const says = [
    `${one ? 'It is' : 'They are'} removed from Google Drive, not only from this PC.${targets.some(t => t.dir) ? ' Everything inside a folder goes with it.' : ''}`,
    waiting.length ? `<strong class="text-warn">${one ? one.dir ? 'Files inside it haven’t' : 'It hasn’t' : 'Some of these haven’t'} finished uploading. This PC may have the only copy, and it can’t be brought back.</strong>`
      : unsure ? `<strong class="text-warn">SKDrive can’t tell whether ${one && !one.dir ? 'it' : 'everything'} has finished uploading. If not, it can’t be brought back.</strong>` : 'Google usually keeps deleted files in its Trash for 30 days.',
    `SKDrive can’t tell whether other people share ${one ? 'this' : 'these'}. If they do, they lose ${one ? 'it' : 'them'} too.`];
  const list = one ? '' : `<ul class="mt-2 max-h-32 overflow-auto text-mute">${targets.slice(0, 50).map(t => `<li class="truncate">${esc(t.name)}</li>`).join('')}${targets.length > 50 ? `<li>And ${(targets.length - 50).toLocaleString()} more</li>` : ''}</ul>`;
  const d = $('ask');
  d.innerHTML = `<h2 id="ask-title" class="text-[15px] font-semibold break-words">Delete ${one ? `“${esc(one.name)}”` : plural(targets.length, 'item')}?</h2>${list}${says.map(s => `<p class="mt-2">${s}</p>`).join('')}<div class="mt-5 flex justify-end gap-2"><button class="btn" data-ask="no">Cancel</button><button class="btn btn-bad" data-ask="yes">Delete</button></div>`;
  d.onclick = e => { const b = e.target.closest('[data-ask]'); if (!b) return; d.close(); if (b.dataset.ask === 'yes') remove(at, targets); };
  d.onclose = () => $('list')?.focus({ focusVisible: false });
  d.showModal(); d.querySelector('[data-ask=no]').focus();
}
async function remove(at, targets) {
  const keys = targets.map(t => keyOf(at.drive, t.path)), failed = [];
  for (const k of keys) opening.set(k, { percent: null, text: 'Deleting', icon: 'trash' });
  shownOpening();
  for (const [n, t] of targets.entries()) {
    try { await invoke('delete_item', { drive: at.drive, path: t.path }); } catch (e) { failed.push([t, e]); }
    opening.delete(keys[n]);
  }
  const done = targets.length - failed.length;
  if (done) toast(`Deleted ${targets.length === 1 ? targets[0].name : plural(done, 'item')}`);
  if (failed.length) toast(`${troubleText(failed[0][1], failed[0][0].name, 'couldn’t be deleted')}${failed.length > 1 ? `. ${failed.length - 1} more couldn’t be deleted` : ''}`);
  shownOpening();
  await relist(at);
}

let renaming = null, moving = false; // the item being renamed, and whether its box is being put back after a redraw
const box = Object.assign(document.createElement('input'), { className: 'w-full rounded border border-accent bg-bg px-1.5 py-0.5 text-ink outline-none', spellcheck: false });
box.setAttribute('aria-label', 'New name');
function startRenaming(i) {
  if (onlyRead()) return toast(troubleText({ kind: 'read_only' }, i.name));
  if (opening.has(keyOf(place.drive, pathOf(i)))) return;
  choose([i]); reveal(i);
  renaming = i; box.value = i.name; box.readOnly = false;
  drawRows();
  const dot = i.name.lastIndexOf('.');
  box.focus(); box.setSelectionRange(0, i.dir || dot < 1 ? i.name.length : dot);
}
/** Rows are redrawn as things change, so the box is moved into the new row with its text and caret. */
function keepRenaming() {
  if (!renaming) return;
  const slot = $('rows').querySelector('[data-rename]'), caret = [box.selectionStart, box.selectionEnd];
  if (!slot) { renaming = null; return; }
  moving = true; slot.append(box); box.focus(); box.setSelectionRange(...caret); moving = false;
}
function stopRenaming() {
  if (!renaming) return;
  renaming = null; drawRows(); $('list')?.focus({ focusVisible: false });
}
async function finishRenaming() {
  const i = renaming, at = place, path = pathOf(i), key = keyOf(at.drive, path), name = box.value.trim();
  if (name === i.name) return stopRenaming();
  if (!name || name.includes('/')) return toast(troubleText({ kind: 'bad_name' }));
  if (folder.items.some(o => o.name === name)) return toast(troubleText({ kind: 'name_taken' }, i.name));
  stopRenaming();
  opening.set(key, { percent: null, text: 'Renaming', icon: 'pencil-simple' }); shownOpening();
  let done;
  try { await invoke('rename_item', { drive: at.drive, path, name }); done = name; }
  catch (t) { toast(troubleText(t, i.name, 'couldn’t be renamed')); }
  opening.delete(key); shownOpening();
  await relist(at, done);
}
box.onblur = () => { if (!moving && document.hasFocus()) stopRenaming(); };
for (const kind of ['mousedown', 'click', 'dblclick', 'contextmenu']) box.addEventListener(kind, e => e.stopPropagation());
box.onkeydown = e => {
  e.stopPropagation();
  if (e.key === 'Enter' && !e.isComposing) finishRenaming(); else if (e.key === 'Escape') stopRenaming(); else return;
  e.preventDefault();
};

/* ---------- details ---------- */
/** The item whose Open menu is showing. */
let menuFor = null;
/** Ways to open an item, besides its default app. */
const ways = i => [...(i.dir ? [] : [['chooser', 'app-window', 'Open with…']]), ...(hasCode ? [['code', 'code', 'Open with VS Code']] : [])];
function openButton(i) {
  const more = ways(i), showing = menuFor === keyOf(place.drive, pathOf(i));
  if (!more.length) return '<button class="btn btn-main flex-1" data-act="open">Open</button>';
  return `<div class="flex flex-1" data-menu><button class="btn btn-main flex-1 rounded-r-none" data-act="open">Open</button><button class="btn btn-main rounded-l-none border-l-white/30" data-act="more" aria-label="More ways to open" title="More ways to open" aria-haspopup="menu" aria-expanded="${showing}">${icon('caret-down')}</button>
    ${showing ? `<div role="menu" aria-label="More ways to open" class="absolute inset-x-5 top-full z-20 -mt-4 rounded-lg border border-line bg-raised p-1 shadow-lg shadow-black/25">${more.map(([act, pic, text]) => `<button role="menuitem" tabindex="-1" class="menu-item" data-act="${act}">${icon(pic, 'text-lg text-mute')}${text}</button>`).join('')}</div>` : ''}</div>`;
}
function showMenu(on, focus) {
  menuFor = on ? keyOf(place.drive, pathOf([...selected][0])) : null;
  drawPanel();
  if (focus) $('panel').querySelector(on ? '[role=menuitem]' : '[data-act=more]')?.focus();
}
function drawPanel() {
  const p = $('panel'), show = panelOpen && place.view === 'files' && folder.is === 'ready';
  p.classList.toggle('hidden', !show); $('details').setAttribute('aria-pressed', panelOpen);
  if (!show) return;
  const items = [...selected], one = items.length === 1 && items[0], files = items.filter(i => !i.dir);
  const t = one ? typeOf(one) : items.length ? [0, 'files', 'text-accent'] : place.path ? [0, 'folder-open', FOLDER[2]] : [0, driveIcon(driveNow()), 'text-accent'];
  const title = one ? one.name : items.length ? `${plural(items.length, 'item')} selected` : place.path ? base(place.path) : driveNow()?.label || '';
  const about = one ? one.dir ? 'Folder' : `${t[3]}, ${size(one.size)}` : items.length ? files.length ? `${size(files.reduce((n, i) => n + i.size, 0))} in ${plural(files.length, 'file')}` : 'Folders' : plural(folder.items.length, 'item') + (notHere().length ? ` on this PC, ${notHere().length.toLocaleString()} more on Google` : '');
  const busy = one && opening.get(keyOf(place.drive, pathOf(one)));
  if (!one || busy || menuFor !== keyOf(place.drive, pathOf(one))) menuFor = null;
  const html = `<div class="flex items-center gap-3 p-5">${icon(t[1], `text-4xl ${t[2]}`, true)}<div class="min-w-0 flex-1"><h2 class="text-[15px] leading-snug font-semibold break-words">${esc(title)}</h2><p class="text-mute">${about}</p></div></div>
    ${one || !items.length ? `<div class="relative flex gap-2 px-5 pb-5">${busy && (busy.percent !== null || busy.saving) ? '<button class="btn flex-1" data-act="stop">Stop</button>' : one ? openButton(one) : '<button class="btn btn-main flex-1" data-act="open">Open</button>'}<button class="btn flex-1" data-act="terminal">Open in Terminal</button></div>` : ''}
    ${items.length ? `<div class="flex gap-2 px-5 pb-5 ${one ? '-mt-3' : ''}"><button class="btn flex-1" data-act="save" ${busy ? 'disabled' : ''}>Download</button>${one && !onlyRead() ? `<button class="btn flex-1" data-act="rename" ${busy ? 'disabled' : ''}>Rename</button>` : ''}${onlyRead() ? '' : `<button class="btn flex-1 text-bad" data-act="delete" ${busy ? 'disabled' : ''}>Delete</button>`}</div>` : ''}
    <section class="border-t border-line p-5" aria-label="Upload status">${statusBox(items)}</section>
    ${items.length && !onlyRead() ? `<section class="border-t border-line p-5">${policyBox(items)}</section>` : ''}
    ${one ? `<dl class="border-t border-line p-5"><dt class="text-xs text-mute">Modified</dt><dd>${one.modified ? new Date(one.modified).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }) : 'Unknown'}</dd></dl>` : items.length ? '' : '<p class="border-t border-line p-5 text-mute">Click a file or folder to see its details. Double-click to open it.</p>'}`;
  if (p.dataset.now === html) return;
  const focused = p.contains(document.activeElement) && (document.activeElement.dataset.act || 'open');
  p.innerHTML = html; p.dataset.now = html;
  if (focused) (p.querySelector(`[data-act="${focused}"]`) || p.querySelector('[data-act]'))?.focus();
}
$('panel').onclick = e => {
  const act = e.target.closest('[data-act]')?.dataset.act, i = [...selected][0];
  const path = i ? pathOf(i) : place.path, what = i?.name || base(place.path) || driveNow()?.label || 'The drive';
  if (act?.startsWith('policy-')) return choosePolicy([...selected], act.slice(7));
  if (act === 'save') return save([...selected]);
  if (act === 'delete') return askDelete([...selected]);
  if (act === 'rename') return startRenaming(i);
  if (act === 'open') i && !i.dir ? open(i) : openOutside('files', path, what);
  if (act === 'terminal') openOutside('terminal', path, what);
  if (act === 'more') showMenu(!menuFor, true);
  if (act === 'chooser' || act === 'code') { showMenu(false, true); open(i, act); }
  if (act === 'stop') invoke('stop_opening', { drive: place.drive, path: pathOf(i) });
};

/* ---------- right-click menu ---------- */
let actions = null; // what each button in the menu does, while it is showing
const explorer = () => { const f = apps?.files, id = localStorage.getItem('files-app'); return f?.list.find(a => a.id === id)?.name || f?.standard || 'File Explorer'; };
/** For an item, or for the open folder when there is none. */
function showActions(i, x, y) {
  const several = i && selected.size > 1 && selected.has(i) && [...selected];
  if (i && !several) choose([i]);
  const path = i ? pathOf(i) : place.path, what = i?.name || base(path) || driveNow()?.label || 'The drive', busy = i && opening.has(keyOf(place.drive, path));
  const stop = ['stop', 'Stop downloading', '', () => invoke('stop_opening', { drive: place.drive, path })];
  const files = text => ['folder-open', `${text} in ${esc(explorer())}`, '', () => openOutside('files', path, what)], terminal = ['terminal-window', 'Open in Terminal', '', () => openOutside('terminal', path, what)];
  const code = hasCode && !busy && ['code', 'Open with VS Code', '', () => open(i || { name: '', dir: true }, 'code', what)];
  const keep = items => [['download-simple', 'Download to Desktop', 'Ctrl+D', () => save(items)], ['folder-simple', 'Download to…', '', () => save(items, true)]];
  const own = !onlyRead(), bin = items => own && ['trash', 'Delete', 'Del', () => askDelete(items)];
  const policy = items => own && ['hard-drives', 'Policy', '', () => togglePolicies(items), 'policy'];
  const change = i && !busy && [...keep([i]), own && ['pencil-simple', 'Rename', 'F2', () => startRenaming(i)], bin([i])];
  const groups = several ? [[policy(several)], [...keep(several), bin(several)]] : !i ? [[files('Open'), terminal, code], [['arrow-clockwise', 'Refresh', 'F5', refreshAll]]]
    : i.dir ? [[['folder', 'Open in SKDrive', 'Enter', () => open(i)], files('Open'), terminal, code], [policy([i])], change || []]
      : [busy ? [stop] : [['arrow-square-out', 'Open', 'Enter', () => open(i)], ['app-window', 'Open with…', '', () => open(i, 'chooser')], code], [files('Show Folder'), terminal], [policy([i])], change || []];
  actions = groups.flat().filter(Boolean);
  const m = $('menu');
  m.innerHTML = groups.filter(g => g.some(Boolean)).map(g => g.filter(Boolean).map(a => `<button role="menuitem" tabindex="-1" class="menu-item" data-n="${actions.indexOf(a)}" ${a[4] ? 'data-policy aria-expanded="false"' : ''}>${icon(a[0], 'text-lg text-mute')}<span class="flex-1 truncate">${a[1]}</span>${a[2] && `<kbd class="font-sans text-xs text-mute">${a[2]}</kbd>`}${a[4] ? icon('caret-down', 'text-mute') : ''}</button>${a[4] ? '<div data-policies class="hidden"></div>' : ''}`).join('')).join('<div role="separator" class="mx-2 my-1 h-px bg-line"></div>');
  m.setAttribute('aria-label', `Actions for ${several ? plural(several.length, 'item') : what}`);
  m.classList.remove('hidden');
  m.style.left = `${Math.max(8, Math.min(x, innerWidth - m.offsetWidth - 8))}px`; m.style.top = `${y}px`; fitMenu();
  m.querySelector('button').focus({ focusVisible: false });
}
const fitMenu = () => { const m = $('menu'); m.style.top = `${Math.max(8, Math.min(parseFloat(m.style.top), innerHeight - m.offsetHeight - 8))}px`; };
let policyFor = []; // the items the open list of policies is for
/** The policies open inside the menu, under Policy, with a tick on the current one. */
function togglePolicies(items) {
  const m = $('menu'), box = m.querySelector('[data-policies]'), on = box.classList.contains('hidden'), now = sharedPolicy(items);
  policyFor = items;
  box.innerHTML = on ? POLICIES.map(([id, pic, name]) => `<button role="menuitemradio" aria-checked="${now === id}" tabindex="-1" class="menu-item pl-9" data-choose="${id}">${icon(pic, 'text-lg text-mute')}<span class="min-w-0 flex-1"><span class="block truncate">${name}</span>${id === 'cloud' ? '<span data-cost class="block text-xs text-mute empty:hidden"></span>' : ''}</span>${now === id ? icon('check', 'text-accent') : ''}</button>`).join('') : '';
  box.classList.toggle('hidden', !on);
  m.querySelector('[data-policy]').setAttribute('aria-expanded', on);
  if (on) { fillCost(); (box.querySelector('[aria-checked=true]') || box.firstChild).focus({ focusVisible: false }); }
  fitMenu();
}
function fillCost() { const c = $('menu').querySelector('[data-cost]'); if (c) { c.textContent = costOf(policyFor); fitMenu(); } }
function hideActions(refocus) {
  if (!actions) return;
  actions = null; $('menu').classList.add('hidden'); $('menu').innerHTML = '';
  if (refocus) $('list')?.focus({ focusVisible: false });
}
$('menu').onclick = e => { const b = e.target.closest('button'), id = b?.dataset.choose; if (id) { hideActions(true); return choosePolicy(policyFor, id); } if (b?.dataset.policy !== undefined) return actions[b.dataset.n][3](); const run = b && actions?.[b.dataset.n]?.[3]; if (run) { hideActions(true); run(); } };
$('menu').onkeydown = e => {
  const all = [...$('menu').querySelectorAll('button')], at = all.indexOf(document.activeElement);
  const to = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[e.key];
  e.stopPropagation();
  if (to !== undefined) all[to].focus();
  else if (e.key === 'Escape' || e.key === 'Tab') hideActions(true);
  else return;
  e.preventDefault();
};
$('main').oncontextmenu = e => {
  // The Menu key is handled with the list's other keys. It would arrive here too, as button 0.
  if (e.button !== 2 || place.view !== 'files' || folder.is !== 'ready' || e.target.closest('[data-sort]')) return;
  showActions(hit(e) || null, e.clientX, e.clientY);
};
// Not pointerdown: that is only sent for the first of several buttons held down.
addEventListener('mousedown', e => { pressed = e.button; if (e.button > 2 || !$('menu').contains(e.target)) hideActions(); }, true);
addEventListener('resize', () => hideActions()); addEventListener('blur', () => hideActions());

/* ---------- transfers ---------- */
/** The status box grows to show this list, which keeps itself up to date while it is open. */
const slim = matchMedia('(width < 760px)');
let hovering = 0, openedAt = 0;
function showTransfers(on) {
  clearTimeout(hovering);
  const p = $('transfers'), box = $('status');
  if ((p.dataset.open === 'true') === on) return;
  // Never smaller than it was, or it could shrink away from the pointer and flicker.
  box.style.minHeight = on && !slim.matches ? `${box.offsetHeight}px` : '';
  if (on) openedAt = performance.now(); else if (p.contains(document.activeElement)) $('list')?.focus({ focusVisible: false });
  p.dataset.open = box.dataset.open = on;
  drawTray();
  if (on) { p.scrollTop = 0; drawTransfers(); }
}
function openTransfersView() { showTransfers(false); if (place.view !== 'transfers') go({ view: 'transfers' }); }
const GONE = 'Uploaded, then deleted, moved or renamed. Keep any originals you still need.';
const UNCHECKED = 'Uploaded, but SKDrive can’t see now whether they are still in the drive. Keep the originals.';
function drawTransfers() {
  const m = $('transfers'), t = picture.transfers();
  if (m.dataset.open !== 'true') return;
  const label = id => drives.find(d => d.id === id)?.label || id;
  const say = r => r.down ? r.down.percent === null ? r.down.other ? 'Downloading' : 'Preparing download' : `Downloading ${r.down.percent}%`
    : r.outcome ? { on_google: `On Google, ${day(r.at * 1000)}`, unconfirmed: `Not confirmed, ${day(r.at * 1000)}`, unchecked: `Uploaded ${day(r.at * 1000)}, not checked since`, gone: 'No longer in the drive', downloaded: `Downloaded, ${day(r.at * 1000)}` }[r.outcome]
    : r.state.is === 'uploading' ? [r.state.percent === null ? 'Uploading' : `Uploading ${r.state.percent}%`, r.state.left === null || r.state.left === undefined ? '' : `${time(r.state.left)} left`].filter(Boolean).join(', ')
    : r.state.is === 'retrying' ? `Failed ${r.state.tries === 1 ? 'once' : `${r.state.tries} times`}, will retry` : r.state.is === 'finishing' ? 'Finishing' : r.state.is === 'waiting' ? 'Waiting to upload' : 'Unknown';
  const row = r => {
    const k = typeOf({ name: r.path }), moving = r.down || ['uploading', 'finishing', 'waiting', 'retrying'].includes(r.state?.is), where = [label(r.drive), ...r.path.split('/')].join(' / ');
    return `<li class="flex items-center"><button data-drive="${esc(r.drive)}" data-file="${esc(r.path)}" title="${esc(where)}${r.size ? `, ${size(r.size)}` : ''}" class="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-1.5 text-left hover:bg-hover">${icon(k[1], `text-2xl ${k[2]}`, true)}<span class="min-w-0 flex-1"><span class="block truncate font-medium">${esc(base(r.path))}</span><span class="block truncate text-xs text-mute">${esc([label(r.drive), ...r.path.split('/').slice(0, -1)].join(' / '))}</span>${moving ? bar(r.state?.is === 'finishing' ? 100 : (r.down || r.state).percent || 0, 'my-1 h-1') : ''}<span class="block text-xs ${moving || (r.outcome && r.outcome !== 'unconfirmed') ? 'text-mute' : 'text-warn'}">${say(r)}</span></span>${r.outcome === 'on_google' ? icon('cloud-check', 'text-lg text-good', true) : ''}</button>${r.down && !r.down.other ? `<button class="rounded-md px-1.5 py-1 text-xs font-medium text-accent hover:bg-hover" data-stop="${esc(r.path)}" data-in="${esc(r.drive)}" aria-label="Stop downloading ${esc(base(r.path))}">Stop</button>` : ''}</li>`;
  };
  // A long queue is cut short. The heading still counts all of it.
  const group = (title, text, list) => list.length ? `<section class="mb-3"><h2 class="px-1.5 font-semibold">${title} (${list.length.toLocaleString()})</h2>${text ? `<p class="px-1.5 text-xs text-mute">${text}</p>` : ''}<ul class="mt-1">${list.slice(0, 100).map(row).join('')}</ul>${list.length > 100 ? `<p class="px-1.5 py-1 text-xs text-mute">And ${(list.length - 100).toLocaleString()} more</p>` : ''}</section>` : '';
  const done = picture.past(), warn = text => `<p class="mb-3 px-1.5 text-xs text-warn">${text}</p>`, on = picture.link === 'on';
  const ups = on ? [...t.uploading, ...t.finishing, ...t.waiting, ...t.unknown] : [], of = outcome => done.filter(f => f.outcome === outcome);
  const off = { connecting: '<p class="mb-3 px-1.5 text-mute">Checking uploads. This takes a few seconds.</p>', other_version: warn('Restart SKDrive. It was updated while it was open, so it can’t say what has uploaded.'),
    not_running: `${warn('SKDrive’s background program isn’t running, so files show Unknown. Keep the originals until it is back.')}<button data-start class="btn btn-main mb-3 w-full">Turn it on</button>` }[picture.link] || warn('Uploads can’t be checked. Keep the originals. SKDrive is trying again.');
  const lists = group('Current', ups.length ? 'Keep the originals of uploads.' : '', [...downloads(), ...ups])
    + (on ? group('Not confirmed', 'Renamed, deleted or cleared before SKDrive saw them finish. Keep the originals.', of('unconfirmed')) + group('Completed', '', of('on_google')) + group('Downloaded', '', picture.downloads().ended) + group('Not checked', UNCHECKED, of('unchecked')) + group('No longer in the drive', GONE, of('gone')) : '');
  const html = `<div class="sticky top-0 z-10 flex items-center justify-between border-b border-line bg-bg py-1 pr-1 pl-3"><h1 class="font-semibold">Transfers</h1><button data-maximise="1" title="Maximise" aria-label="Maximise Transfers" class="grid size-7 place-content-center rounded-md hover:bg-hover">${icon('arrows-out-simple', 'text-base')}</button></div><div class="px-1.5 pt-2.5">${!on ? off : t.unread ? warn(`${plural(t.unread, 'drive')} can’t be checked, so uploads to ${t.unread === 1 ? 'it' : 'them'} are missing here. Keep the originals.`) : ''}${lists || (on ? '<p class="mb-3 px-1.5 text-mute">Nothing uploading or downloading. Files you copy into a drive show here.</p>' : '')}</div>`;
  putList(m, html, m, () => m);
}
/** The same files with more room, opened by the box's maximise button. */
function drawTransfersView() {
  const m = $('main'), t = picture.transfers();
  const label = id => drives.find(d => d.id === id)?.label || id;
  const downs = downloads(), say = s => s.is === 'uploading' ? [s.percent === null ? 'Uploading' : `${s.percent}%`, s.left === null || s.left === undefined ? '' : `${time(s.left)} left`].filter(Boolean).join(', ') : s.is === 'retrying' ? `Failed ${s.tries === 1 ? 'once' : `${s.tries} times`}, will retry` : s.is === 'finishing' ? 'Finishing' : s.is === 'waiting' ? 'Waiting' : 'Unknown';
  const row = r => { const k = typeOf({ name: r.path }); return `<li class="flex items-center gap-2"><button data-drive="${esc(r.drive)}" data-file="${esc(r.path)}" title="Show in its folder" class="flex min-w-0 flex-1 items-center gap-3 rounded-lg px-3 py-2.5 text-left hover:bg-hover">${icon(k[1], `text-3xl ${k[2]}`, true)}<span class="min-w-0 flex-1"><span class="flex items-baseline justify-between gap-4"><span class="truncate font-medium">${esc(base(r.path))}</span><span class="shrink-0 text-mute tabular-nums">${r.down ? r.down.percent === null ? r.down.other ? 'Downloading' : 'Preparing' : `${r.down.percent}%` : r.at ? day(r.at * 1000) : say(r.state)}</span></span>${(r.down || r.state?.is === 'uploading') && (r.down || r.state).percent !== null ? bar((r.down || r.state).percent, 'my-1.5 h-1.5') : ''}<span class="block truncate text-xs text-mute">${esc([label(r.drive), ...r.path.split('/').slice(0, -1)].join(' / '))}${r.size ? `, ${size(r.size)}` : ''}</span></span></button>${r.down && !r.down.other ? `<button class="btn" data-stop="${esc(r.path)}" data-in="${esc(r.drive)}" aria-label="Stop downloading ${esc(base(r.path))}">Stop</button>` : ''}</li>`; };
  // A long queue is cut short. The heading still counts all of it.
  const group = (title, text, list) => list.length ? `<section class="mb-7"><h2 class="px-3 text-[15px] font-semibold">${title} (${list.length.toLocaleString()})</h2><p class="mb-1.5 px-3 text-mute">${text}</p><ul>${list.slice(0, 100).map(row).join('')}</ul>${list.length > 100 ? `<p class="px-3 py-2 text-mute">And ${(list.length - 100).toLocaleString()} more</p>` : ''}</section>` : '';
  const done = picture.past(), of = outcome => done.filter(f => f.outcome === outcome);
  const moving = group('Downloading', 'Coming from the drive to this PC.', downs);
  let html;
  if (picture.link === 'connecting') html = note('clock', 'Checking uploads', 'This takes a few seconds.');
  else if (picture.link === 'not_running') html = note('cloud-slash', 'Upload status is off', 'SKDrive’s background program isn’t running, so files show Unknown. Keep the originals until it is back.', '<button data-start class="btn btn-main mt-3">Turn it on</button>');
  else if (picture.link === 'other_version') html = note('warning', 'Restart SKDrive', 'It was updated while it was open. Until it restarts, it can’t say what has uploaded.');
  else if (picture.link !== 'on') html = note('cloud-slash', 'Uploads can’t be checked', 'Keep the originals. SKDrive is trying again.');
  else {
    const all = moving + (t.unread ? `<p class="mb-6 flex gap-2.5 px-3 text-warn">${icon('warning', 'mt-px text-lg', true)}${plural(t.unread, 'drive')} can’t be checked, so uploads to ${t.unread === 1 ? 'it' : 'them'} are missing here. Keep the originals.</p>` : '')
      + group('Uploading', 'Keep the originals until these finish.', t.uploading)
      + group('Finishing', 'SKDrive is making sure these uploaded. Keep the originals for a few more seconds.', t.finishing) + group('Waiting', 'Only on this PC so far. Keep the originals.', t.waiting)
      + group('Unknown', 'SKDrive can’t read what happened to these. Keep the originals.', t.unknown)
      + group('Not confirmed', 'Renamed, deleted or cleared before SKDrive saw them finish. Keep the originals.', of('unconfirmed'))
      + group('On Google', 'These uploaded, and are still in the drive.', of('on_google'))
      + group('Downloaded', 'Copied from the drive to this PC.', picture.downloads().ended)
      + group('Not checked', UNCHECKED, of('unchecked')) + group('No longer in the drive', GONE, of('gone'));
    html = all ? `<div data-scroll class="min-h-0 flex-1 overflow-auto px-3 py-6"><div class="mx-auto max-w-2xl">${all}</div></div>` : note('cloud-check', 'Nothing uploading or downloading', 'Files you copy into a drive show here until they’re on Google. Downloads show here too.');
  }
  if (picture.link !== 'on' && moving) html = `<div data-scroll class="min-h-0 flex-1 overflow-auto px-3 py-6"><div class="mx-auto max-w-2xl">${moving}${html}</div></div>`;
  putList(m, html, m.querySelector('[data-scroll]'), () => m.querySelector('[data-scroll]'));
}
/** Redraws a list without losing the scroll position or the keyboard's place. */
function putList(m, html, scroller, next) {
  if (m.dataset.now === html && m.firstChild) return;
  const top = scroller?.scrollTop || 0, held = m.contains(document.activeElement) ? { ...document.activeElement.dataset } : null;
  m.innerHTML = html; m.dataset.now = html;
  if (next()) next().scrollTop = top;
  if (held) ([...m.querySelectorAll('button')].find(b => (held.file && b.dataset.file === held.file && b.dataset.drive === held.drive) || (held.stop && b.dataset.stop === held.stop && b.dataset.in === held.in) || (held.maximise && b.dataset.maximise)) || m).focus({ focusVisible: false });
}
const drawLists = () => { drawTransfers(); if (place.view === 'transfers') drawTransfersView(); };
/** What the buttons in either list do. Says whether it was one of them. */
function listClick(e) {
  const on = name => e.target.closest(`[data-${name}]`), stop = on('stop'), f = on('file'), start = on('start');
  if (stop) invoke('stop_opening', { drive: stop.dataset.in, path: stop.dataset.stop });
  else if (start) {
    start.disabled = true;
    invoke('start_background').then(() => toast('Turning on upload status'), e => { toast(e?.kind === 'missing' ? 'SKDrive’s background program isn’t installed on this PC' : `It couldn’t be turned on. ${e?.detail || ''}`); start.disabled = false; });
  } else if (on('maximise')) openTransfersView();
  else if (f) {
    const drive = f.dataset.drive, path = parent(f.dataset.file), name = base(f.dataset.file);
    if (slim.matches) showTransfers(false);
    const it = place.view === 'files' && place.drive === drive && place.path === path && rows().find(i => i.name === name);
    if (it) { choose([it]); reveal(it); $('list')?.focus({ focusVisible: false }); } else go({ drive, path }, { select: name });
  } else return false;
  return true;
}
$('main').addEventListener('click', e => {
  if (listClick(e)) return;
  if (e.target.closest('[data-why]')) return $('nav-settings').click();
  const s = e.target.closest('[data-sort]');
  if (s) { const key = s.dataset.sort; sort = [key, sort[0] === key && !sort[1]]; shown = null; drawMain(); $('main').querySelector(`[data-sort="${key}"]`).focus({ focusVisible: false }); }
});

/* ---------- settings ---------- */
let apps = null; // the file explorers and terminals on this PC
async function findApps() {
  const now = await invoke('installed_apps').catch(() => null);
  if (!now || JSON.stringify(now) === JSON.stringify(apps)) return;
  apps = now;
  if (place.view === 'settings') drawSettings();
}
function appChoice(kind, label, about) {
  const { standard, list } = apps?.[kind] || { standard: null, list: [] }, chosen = localStorage.getItem(`${kind}-app`);
  return `<div class="mt-6 flex flex-wrap items-center gap-3"><div class="mr-auto"><label for="${kind}-app" class="font-medium">${label}</label><p class="text-mute">${about}</p></div>
    <select id="${kind}-app" data-app="${kind}" class="w-56 rounded-lg border border-line bg-raised px-3 py-2 hover:bg-hover"><option value="">System default${standard ? ` (${esc(standard)})` : ''}</option>${list.map(a => `<option value="${esc(a.id)}" ${a.id === chosen ? 'selected' : ''}>${esc(a.name)}</option>`).join('')}</select></div>`;
}
let background = null; // SKDrive's background program: installed, on at sign-in, and running
async function findBackground() {
  const now = await invoke('background').catch(() => null);
  if (JSON.stringify(now) === JSON.stringify(background)) return;
  background = now;
  if (place.view === 'settings') drawSettings();
}
async function setBackground(on) {
  $('background').disabled = true;
  try { await invoke('set_background', { on }); }
  catch (e) { toast(`It couldn’t be turned ${on ? 'on' : 'off'}. ${e?.detail || ''}`); }
  background = null; await findBackground();
  if (place.view === 'settings') $('background')?.focus({ focusVisible: false });
}
function backgroundSwitch() {
  const { installed, on, running } = background || {};
  const about = !background ? '' : !installed ? 'SKDrive’s background program isn’t installed on this PC' : on && !running ? 'Not running now. It starts when you next sign in' : 'Shows upload notifications, upload states and the top bar icon';
  return `<div class="mt-6 flex items-center gap-3"><div class="mr-auto"><label for="background" class="font-medium">Start at sign-in and run in the background</label><p id="background-about" class="text-mute">${about}</p><p class="text-mute">Turning this off doesn’t stop your drives. They still start and upload</p></div>
    <input type="checkbox" role="switch" id="background" aria-describedby="background-about" ${on ? 'checked' : ''} ${installed ? '' : 'disabled'} class="relative h-6 w-11 shrink-0 appearance-none rounded-full border border-line bg-raised transition-colors before:absolute before:top-0.5 before:left-0.5 before:size-4.5 before:rounded-full before:bg-mute before:transition-transform checked:bg-accent checked:before:translate-x-5 checked:before:bg-white focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-50"></div>`;
}
function policyChoice() {
  const p = picture.place, off = !p || picture.link !== 'on';
  const about = off ? 'Can’t be shown while the background program is off' : 'For files you copy in. A folder’s own policy wins';
  const kept = off ? '' : !p.folder ? 'Nothing is kept yet' : !p.available ? `The drive that holds them isn’t connected: ${esc(p.folder)}` : `${size(p.held)} in ${esc(p.folder)}${p.strays ? `. ${plural(p.strays, 'file')} there ${p.strays === 1 ? 'isn’t' : 'aren’t'} from Google and won’t be uploaded` : ''}`;
  return `<div class="mt-6 flex flex-wrap items-center gap-3"><div class="mr-auto"><label for="new-files" class="font-medium">Policy for new files</label><p class="text-mute">${about}</p></div>
    <select id="new-files" ${off ? 'disabled' : ''} class="w-56 rounded-lg border border-line bg-raised px-3 py-2 hover:bg-hover disabled:opacity-50">${POLICIES.map(([id, , name]) => `<option value="${id}" ${p?.new_files === id ? 'selected' : ''}>${name}</option>`).join('')}</select></div>
    ${off ? '' : `<div class="mt-6 flex items-center gap-3"><div class="mr-auto min-w-0"><p class="font-medium">Kept files</p><p class="break-words ${p.available ? 'text-mute' : 'text-warn'}">${kept}</p></div>${p.folder && p.available ? '<button id="open-kept" class="btn shrink-0">Open folder</button>' : ''}</div>`}`;
}
function drawPolicyChoice() {
  const box = $('policy-choice'), html = policyChoice();
  if (!box || box.dataset.now === html) return;
  const held = box.contains(document.activeElement) && document.activeElement.id;
  box.innerHTML = html; box.dataset.now = html;
  $('new-files').onchange = async e => {
    try { await invoke('choose_for_new_files', { policy: e.target.value }); toast(`New files: ${policyOf(e.target.value)[2]}`); }
    catch (t) { toast(troubleText(t, 'The policy', 'couldn’t be changed')); delete box.dataset.now; drawPolicyChoice(); }
  };
  if ($('open-kept')) $('open-kept').onclick = () => invoke('open_kept_folder', { chosen: localStorage.getItem('files-app') }).catch(t => toast(troubleText(t, 'The kept folder')));
  if (held) $(held)?.focus({ focusVisible: false });
}
function drawSettings() {
  const now = window.theme.get();
  $('main').innerHTML = `<div class="min-h-0 flex-1 overflow-auto px-6 py-6"><div class="mx-auto max-w-xl">
    <div role="radiogroup" aria-labelledby="theme-label" class="flex flex-wrap items-center gap-3"><span id="theme-label" class="mr-auto font-medium">Appearance</span><div class="flex rounded-lg border border-line bg-raised p-0.5">${[['system', 'System'], ['light', 'Light'], ['dark', 'Dark']].map(([v, t]) => `<label class="rounded-md px-3 py-1.5 text-mute has-checked:bg-sel has-checked:text-ink has-focus-visible:outline-2 has-focus-visible:outline-accent"><input type="radio" name="theme" value="${v}" ${now === v ? 'checked' : ''} class="sr-only">${t}</label>`).join('')}</div></div>
    ${appChoice('files', 'File explorer', 'Used by Open, for folders')}${appChoice('terminal', 'Terminal', 'Used by Open in Terminal')}<div id="policy-choice"></div>${backgroundSwitch()}
    ${problems.length ? `<h2 class="mt-9 text-[15px] font-semibold">Drives SKDrive can’t use</h2><ul class="mt-2 space-y-2">${problems.map(p => `<li><span class="block font-medium">${esc(p.service)}</span><span class="text-mute">${esc(p.reason)}</span></li>`).join('')}</ul>` : ''}</div></div>`;
  $('main').querySelectorAll('[name=theme]').forEach(r => r.onchange = () => window.theme.set(r.value));
  drawPolicyChoice();
  $('background').onchange = e => setBackground(e.target.checked);
  $('main').querySelectorAll('[data-app]').forEach(s => s.onchange = () => localStorage.setItem(`${s.dataset.app}-app`, s.value));
}

$('panel').onkeydown = e => {
  const menu = $('panel').querySelector('[role=menu]');
  if (!menu) { if (e.key === 'ArrowDown' && e.target.dataset.act === 'more') { e.preventDefault(); showMenu(true, true); } return; }
  const all = [...menu.children], at = all.indexOf(document.activeElement);
  if (e.key === 'Tab') return showMenu(false, true);
  const to = { ArrowDown: at + 1, ArrowUp: at < 0 ? -1 : at - 1, Home: 0, End: -1 }[e.key];
  if (e.key === 'Escape') showMenu(false, true); else if (to !== undefined) all.at(to % all.length).focus(); else return;
  e.preventDefault();
};
addEventListener('mousedown', e => { if (menuFor && !e.target.closest('[data-menu]')) showMenu(false); });

/** `undo` puts back what the message is about. */
function toast(text, undo) {
  const e = document.createElement('div');
  e.className = 'pointer-events-auto max-w-full rounded-lg border border-line bg-raised px-4 py-2.5 break-words shadow-lg shadow-black/25';
  e.textContent = text;
  if (undo) {
    const b = Object.assign(document.createElement('button'), { className: 'ml-3 font-semibold text-accent hover:underline', textContent: 'Undo', onclick: () => { e.remove(); undo(); } });
    e.append(b);
  }
  $('toasts').append(e);
  while ($('toasts').children.length > 2) $('toasts').firstChild.remove();
  setTimeout(() => e.remove(), undo ? 10000 : 6000);
}

/* ---------- wiring ---------- */
$('back').onclick = () => step(back, forward); $('forward').onclick = () => step(forward, back); $('up').onclick = goUp;
$('tray').onclick = openTransfersView;
// Pointing at the box shows the list. The short waits ignore a pointer that is only passing.
$('status').onpointerenter = e => { clearTimeout(hovering); if (e.pointerType === 'mouse' && place.view !== 'transfers') hovering = setTimeout(showTransfers, 150, true); };
const leave = () => { clearTimeout(hovering); hovering = setTimeout(showTransfers, 300, false); };
$('status').onpointerleave = leave;
// The box isn't told that the pointer left if what was under it has been redrawn, such as after Stop.
addEventListener('pointerover', e => { if ($('transfers').dataset.open === 'true' && !e.target.closest('#status')) leave(); });
let pointer = [0, 0];
$('status').onpointermove = e => { if ($('transfers').dataset.open !== 'true') pointer = [e.clientX, e.clientY]; };
// The list appears under the pointer. A quick click without moving was meant for the phoenix.
$('status').addEventListener('click', e => { if ($('transfers').contains(e.target) && performance.now() - openedAt < 500 && Math.hypot(e.clientX - pointer[0], e.clientY - pointer[1]) < 8) { e.stopPropagation(); openTransfersView(); } }, true);
$('transfers').onclick = listClick;
addEventListener('mousedown', e => { if (!e.target.closest('#status')) showTransfers(false); }, true);
addEventListener('keydown', e => { if (e.key === 'Escape' && $('transfers').dataset.open === 'true' && !$('ask').open && !actions) { e.preventDefault(); e.stopPropagation(); showTransfers(false); } }, true);
$('nav-settings').onclick = () => { if (place.view !== 'settings') go({ view: 'settings' }); findApps(); findBackground(); };
$('details').onclick = () => { panelOpen = !panelOpen; drawPanel(); drawRows(); };
$('drives').onclick = e => { const b = e.target.closest('button'); if (b) b.dataset.drive !== undefined ? go({ drive: b.dataset.drive }) : $('nav-settings').click(); };
$('crumb').onclick = e => { const b = e.target.closest('button'); if (b) go({ path: b.dataset.path }); };
$('search').oninput = e => { query = e.target.value; selected.clear(); cursor = anchor = null; shown = null; drawMain(); drawPanel(); };
$('search').onkeydown = e => {
  if (e.key === 'Escape') { e.target.value = ''; e.target.oninput(e); }
  if (e.key === 'ArrowDown' && $('list')) { e.preventDefault(); $('list').focus(); choose([rows()[0]]); }
};
addEventListener('keydown', e => {
  const act = e.altKey && e.key === 'ArrowLeft' ? () => step(back, forward) : e.altKey && e.key === 'ArrowRight' ? () => step(forward, back) : e.altKey && e.key === 'ArrowUp' ? goUp
    : e.ctrlKey && e.key === 'f' && place.view === 'files' ? () => $('search').focus() : e.key === 'F5' || (e.ctrlKey && e.key === 'r') ? refreshAll : null;
  if (act) { e.preventDefault(); act(); }
});
addEventListener('mouseup', e => { if (e.button === 3) step(back, forward); if (e.button === 4) step(forward, back); });
// The web view's own menu offers Reload and Back, which mean something else here.
addEventListener('contextmenu', e => { if (e.target.tagName !== 'INPUT') e.preventDefault(); });
// In a narrow window the panel covers the upload column, so it starts closed there.
const narrow = matchMedia('(max-width: 860px)');
narrow.onchange = () => { panelOpen = !narrow.matches; drawPanel(); };
addEventListener('resize', drawRows);
addEventListener('focus', () => { findDrives(); refresh(); if (Date.now() - google.at > 15000) askSoon(); });

let drawing = false;
function uploadsChanged() {
  if (drawing) return;
  drawing = true;
  requestAnimationFrame(() => { drawing = false; drawTray(); drawLists(); drawCells(); drawPanel(); drawPolicyChoice(); });
}
await listen('link', ({ payload: p }) => {
  if (p.is === 'lost') picture.lost(p.why);
  else {
    picture.apply(p.message, p.checks);
    if (p.message.type === 'files' && p.message.drive === place.drive) refresh();
  }
  uploadsChanged();
});
draw();
invoke('follow_uploads');
findApps();
await findDrives();
setInterval(findDrives, 5000);
setInterval(refresh, 10000);
setInterval(() => { if (Date.now() - google.at > 60000) askGoogle(); }, 5000);
