import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Picture, sorted, size, time } from '../../ui/states.js';

const f = (state, size = 60) => ({ state, size, modified: '' });
const setup = (files, live = {}) => {
  const p = new Picture();
  p.apply({ type: 'files', drive: 'g', files }, 0);
  p.apply({ type: 'progress', drive: 'g', files: live }, 0);
  p.apply({ type: 'checked', read: ['g'], unread: [] }, 1);
  return p;
};
const check = (p, n) => p.apply({ type: 'checked', read: ['g'], unread: [] }, n);

test('records decide, and progress only adds to a waiting file', () => {
  const up = { kind: 'uploading', percent: 40, sent: 24, speed: 6, seconds_left: 6 };
  const p = setup({ a: f('waiting'), b: f('waiting'), c: f('on_google'), d: f('unknown'), e: f('waiting') },
    { a: up, c: up, d: up, e: { kind: 'retrying', tries: 3 } });
  assert.deepEqual(p.file('g', 'a', 0), { is: 'uploading', percent: 40, left: 6, speed: 6 });
  assert.equal(p.file('g', 'b', 0).is, 'waiting');
  assert.equal(p.file('g', 'c', 0).is, 'on_google');
  assert.equal(p.file('g', 'd', 0).is, 'unknown');
  assert.deepEqual(p.file('g', 'e', 0), { is: 'retrying', tries: 3 });
});

test('a file with no record needs two scans after it was listed', () => {
  const p = setup({});
  assert.equal(p.file('g', 'x', 1).is, 'checking');
  check(p, 2);
  assert.equal(p.file('g', 'x', 1).is, 'checking');
  check(p, 3);
  assert.equal(p.file('g', 'x', 1).is, 'nothing');
  assert.equal(p.file('g', 'x', 3).is, 'checking');
});

test('scans that could not read the drive do not count', () => {
  const p = setup({});
  p.apply({ type: 'checked', read: [], unread: ['g'] }, 2);
  assert.equal(p.file('g', 'x', 1).is, 'unknown');
  check(p, 3);
  assert.equal(p.file('g', 'x', 1).is, 'checking');
  check(p, 4);
  assert.equal(p.file('g', 'x', 1).is, 'nothing');
});

test('rule 1 and 3: a lost link makes everything unknown, then it comes back', () => {
  for (const why of ['silent', 'not_running', 'other_version']) {
    const p = setup({ a: f('on_google') });
    p.finished = [{}];
    p.lost(why);
    assert.equal(p.file('g', 'a', 0).is, 'unknown');
    assert.equal(p.folder('g', '', 0).is, 'unknown');
    assert.deepEqual([p.transfers().count, p.finished.length], [0, 0]);
    p.apply({ type: 'files', drive: 'g', files: { a: f('on_google') } }, 5);
    assert.equal(p.file('g', 'a', 0).is, 'checking');
    check(p, 6);
    assert.equal(p.file('g', 'a', 0).is, 'on_google');
  }
});

test('rule 2: one unread drive does not hide another', () => {
  const p = setup({ a: f('on_google') });
  p.apply({ type: 'files', drive: 'h', files: { a: f('on_google') } }, 1);
  p.apply({ type: 'checked', read: ['g'], unread: ['h'] }, 2);
  assert.equal(p.file('g', 'a', 0).is, 'on_google');
  assert.equal(p.file('h', 'a', 0).is, 'unknown');
  assert.equal(p.transfers().unread, 1);
});

test('only a finished file still in its drive is called on Google, and one uploading again is left out', () => {
  const p = setup({ a: f('waiting'), b: f('on_google') });
  const done = (path, here, outcome = 'on_google') => ({ mount: 'g', path, size: 5, at: 7, outcome, here });
  p.apply({ type: 'finished', files: [done('a', 'yes'), done('b', 'yes'), done('c', 'gone'), done('d', 'unchecked'), done('e'), done('f', 'yes', 'unconfirmed')] }, 3);
  assert.deepEqual(p.past().map(f => [f.path, f.outcome]), [['b', 'on_google'], ['c', 'gone'], ['d', 'unchecked'], ['e', 'unchecked'], ['f', 'unconfirmed']]);
});

test('nothing is said before the first scan is reported', () => {
  const p = new Picture();
  assert.equal(p.file('g', 'a', 0).is, 'checking');
  p.apply({ type: 'files', drive: 'g', files: { a: f('on_google') } }, 0);
  assert.equal(p.file('g', 'a', 0).is, 'checking');
});

test('folders count what is inside them at any depth, and never say On Google', () => {
  const p = setup({ 'A/x': f('waiting'), 'A/B/y': f('waiting'), 'AB/z': f('unknown'), 'C/w': f('on_google') });
  check(p, 2); check(p, 3);
  assert.deepEqual(p.folder('g', 'A', 1), { is: 'some', waiting: 2 });
  assert.deepEqual(p.folder('g', 'A/B', 1), { is: 'some', waiting: 1 });
  assert.equal(p.folder('g', 'AB', 1).is, 'unknown');
  assert.equal(p.folder('g', 'C', 1).is, 'nothing');
  assert.deepEqual(p.folder('g', '', 1), { is: 'some', waiting: 2 });
});

test('names that JavaScript knows are still only names', () => {
  const p = setup({});
  check(p, 2); check(p, 3);
  assert.equal(p.file('g', 'constructor', 1).is, 'nothing');
});

test('a finishing file stays in Transfers and is never On Google', () => {
  const p = setup({ 'A/a': f('finishing', 100), b: f('waiting', 50) }, { 'A/a': { kind: 'uploading', percent: 30, sent: 30 } });
  assert.deepEqual(p.file('g', 'A/a', 0), { is: 'finishing' });
  assert.deepEqual(p.folder('g', 'A', 0), { is: 'some', waiting: 1 });
  const t = p.transfers();
  assert.deepEqual([t.count, t.finishing.length, t.uploading.length, t.waiting.length, t.total, t.sent], [2, 1, 0, 1, 150, 100]);
});

test('transfers add up what is left', () => {
  const p = setup({ a: f('waiting', 100), b: f('waiting', 50), c: f('on_google', 9), d: f('unknown') },
    { a: { kind: 'uploading', percent: 30, sent: 30, speed: null, seconds_left: null } });
  const t = p.transfers();
  assert.deepEqual([t.count, t.uploading.length, t.waiting.length, t.unknown.length, t.total, t.sent], [2, 1, 1, 1, 150, 30]);
});

test('sorting keeps folders first and counts like a person', () => {
  const i = (name, dir, size, modified) => ({ name, dir, size, modified });
  const items = [i('f10', false, 1, 5), i('f2', false, 9, 1), i('z', true, 0, 9)];
  const by = (k, d) => sorted(items, k, d, x => ({ is: x.name === 'f2' ? 'waiting' : 'nothing' })).map(x => x.name).join();
  assert.equal(by('name', false), 'z,f2,f10');
  assert.equal(by('name', true), 'z,f10,f2');
  assert.equal(by('size', true), 'z,f2,f10');
  assert.equal(by('modified', false), 'z,f10,f2');
  assert.equal(by('status', false), 'z,f2,f10');
});

test('sizes and times read plainly', () => {
  assert.deepEqual([0, 1500, 2.5e6, 48e6, 5.2e9].map(size), ['0 B', '2 KB', '2.5 MB', '48 MB', '5.2 GB']);
  assert.deepEqual([2, 45, 600, 7300].map(time), ['a few seconds', 'about 45 seconds', 'about 10 minutes', 'about 2 hours']);
});

test('a storage choice covers what is inside it, and says how far it has got', () => {
  const p = new Picture(), at = (path, dir = false) => { const { policy, is } = p.storage('d', path, dir); return `${policy} ${is}`; };
  assert.deepEqual(p.storage('d', 'a'), { policy: null });
  p.apply({ type: 'files', drive: 'd', files: { 'k/new': { state: 'waiting' }, 'c/up': { state: 'waiting' } } }, 1);
  p.apply({ type: 'place', place: { new_files: 'keep', available: true } }, 1);
  assert.equal(at('a'), 'auto done');
  p.apply({ type: 'kept', drive: 'd', kept: { choices: { k: 'keep', 'k/c': 'cloud', c: 'cloud', t: 'thirty' }, files: { 'k/a': { is: 'kept' }, 'k/b': { is: 'no_room', needed: 9, free: 1 }, 'k/c/x': { is: 'later' }, 't/old': { is: 'cleared' }, 'k/s': { is: 'downloading' } } } }, 1);
  assert.deepEqual(['k/a', 'k/b', 'k/s', 'k/other', 'k/new', 'k/c/x', 'k/c/y', 'c/up', 't/old', 'kk'].map(f => at(f)),
    ['keep done', 'keep no_room', 'keep downloading', 'keep soon', 'keep after_upload', 'cloud clearing', 'cloud done', 'cloud after_upload', 'thirty cleared', 'auto done']);
  assert.deepEqual([at('k', true), at('t', true), p.storage('d', 'k/a').from, p.storage('d', 'k', true).from], ['keep no_room', 'thirty done', 'k', undefined]);
  p.apply({ type: 'place', place: { new_files: 'keep', available: false } }, 1);
  assert.equal(at('k/a'), 'keep unavailable');
  p.lost('lost');
  assert.deepEqual(p.storage('d', 'k/a'), { policy: null });
});

test('downloads by any app are listed, and one that starts again is not also listed as ended', () => {
  const p = new Picture();
  p.apply({ type: 'files', drive: 'd', files: { a: { state: 'on_google', size: 9 }, up: { state: 'waiting', size: 5 } } }, 1);
  p.apply({ type: 'progress', drive: 'd', files: { a: { kind: 'downloading', percent: 40, seconds_left: 3 }, new: { kind: 'downloading', percent: null, seconds_left: null }, up: { kind: 'uploading', percent: 1, sent: 1 } } }, 1);
  p.apply({ type: 'downloaded', files: [{ mount: 'd', path: 'b', size: 2, at: 7 }, { mount: 'd', path: 'a', size: 9, at: 3 }] }, 1);
  p.apply({ type: 'checked', read: ['d'], unread: [] }, 1);
  assert.deepEqual(p.downloads(), {
    now: [{ drive: 'd', path: 'a', size: 9, percent: 40 }, { drive: 'd', path: 'new', size: 0, percent: null }],
    ended: [{ drive: 'd', path: 'b', size: 2, at: 7, outcome: 'downloaded' }],
  });
  // It says nothing about uploads: the file is as much on Google as before.
  assert.equal(p.file('d', 'a', 0).is, 'on_google');
  assert.equal(p.transfers().count, 1);
  p.lost('lost');
  assert.deepEqual(p.downloads(), { now: [], ended: [] });
});
