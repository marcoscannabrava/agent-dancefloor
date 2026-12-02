'use strict';
// dancefloor trajectory explorer. No dependencies.

const D = JSON.parse(document.getElementById('data').textContent);
const app = document.getElementById('app');

// ---------- Small helpers ----------
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'html') el.innerHTML = v;
    else if (k === 'text') el.textContent = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'style' && typeof v === 'object') Object.assign(el.style, v);
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat(Infinity)) if (kid != null && kid !== false) el.append(kid instanceof Node ? kid : String(kid));
  return el;
}
const store = {
  get(k, d) { try { const v = localStorage.getItem('df-x-' + k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { try { localStorage.setItem('df-x-' + k, JSON.stringify(v)); } catch { /* private mode */ } },
};
function fmtMs(ms) {
  if (ms == null || isNaN(ms)) return '–';
  if (ms < 1000) return Math.round(ms) + 'ms';
  const s = ms / 1000;
  if (s < 60) return s.toFixed(s < 10 ? 1 : 0) + 's';
  const m = Math.floor(s / 60), r = Math.round(s % 60);
  if (m < 60) return m + 'm ' + r + 's';
  return Math.floor(m / 60) + 'h ' + (m % 60) + 'm';
}
function fmtTok(n) {
  if (n == null) return '–';
  if (n < 1000) return String(n);
  if (n < 1e6) return (n / 1000).toFixed(n < 10000 ? 1 : 0) + 'k';
  return (n / 1e6).toFixed(2) + 'M';
}
const fmtTime = ts => ts ? new Date(ts).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' }) : '';
const fmtDate = ts => ts ? new Date(ts).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' }) : '';
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;
const firstLine = (s, n = 140) => { const l = String(s || '').trim().split('\n')[0]; return l.length > n ? l.slice(0, n) + '…' : l; };
function toast(msg) {
  const t = h('div', { class: 'toast', text: msg });
  document.body.append(t);
  setTimeout(() => t.remove(), 1600);
}
async function copy(text, what = 'Copied') {
  try { await navigator.clipboard.writeText(text); toast(what); }
  catch {
    const ta = h('textarea', { style: { position: 'fixed', opacity: 0 } }); ta.value = text;
    document.body.append(ta); ta.select();
    try { document.execCommand('copy'); toast(what); } catch { toast('Copy failed'); }
    ta.remove();
  }
}

// ---------- Markdown (escape first, then format) ----------
function md(src) {
  const lines = String(src ?? '').replace(/\r\n?/g, '\n').split('\n');
  const out = [], para = [];
  const flush = () => { if (para.length) { out.push('<p>' + inline(para.join('\n')) + '</p>'); para.length = 0; } };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    let m;
    if ((m = line.match(/^\s*(`{3,}|~{3,})\s*([\w+#.-]*)/))) {
      flush();
      const fence = m[1], buf = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) buf.push(lines[i++]);
      i++;
      out.push(`<pre class="code" data-lang="${esc(m[2])}"><code>${esc(buf.join('\n'))}</code></pre>`);
      continue;
    }
    if ((m = line.match(/^(#{1,6})\s+(.*)$/))) { flush(); const n = m[1].length; out.push(`<h${n}>${inline(m[2])}</h${n}>`); i++; continue; }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) { flush(); out.push('<hr>'); i++; continue; }
    if (/^\s*>/.test(line)) {
      flush();
      const buf = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) buf.push(lines[i++].replace(/^\s*> ?/, ''));
      out.push('<blockquote>' + md(buf.join('\n')) + '</blockquote>');
      continue;
    }
    if (/^\s*\|.*\|\s*$/.test(line) && /^\s*\|?\s*:?-{2,}/.test(lines[i + 1] || '')) {
      flush();
      const row = l => l.trim().replace(/^\||\|$/g, '').split('|').map(c => inline(c.trim()));
      const head = row(line);
      i += 2;
      const body = [];
      while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) body.push(row(lines[i++]));
      out.push('<table><thead><tr>' + head.map(c => `<th>${c}</th>`).join('') + '</tr></thead><tbody>' +
        body.map(r => '<tr>' + r.map(c => `<td>${c}</td>`).join('') + '</tr>').join('') + '</tbody></table>');
      continue;
    }
    if ((m = line.match(/^(\s*)([-*+]|\d+[.)])\s+/))) {
      flush();
      const indent = m[1].length, ordered = /\d/.test(m[2]);
      const items = [];
      while (i < lines.length) {
        const l = lines[i];
        const im = l.match(/^(\s*)([-*+]|\d+[.)])\s+(.*)$/);
        if (im && im[1].length <= indent + 1) { items.push([im[3]]); i++; continue; }
        if (l.trim() === '') {
          const next = lines[i + 1] || '';
          if (/^\s+\S/.test(next) && items.length) { items[items.length - 1].push(''); i++; continue; }
          break;
        }
        if (items.length && (/^\s/.test(l))) { items[items.length - 1].push(l.replace(new RegExp('^\\s{0,' + (indent + 4) + '}'), '')); i++; continue; }
        break;
      }
      const tag = ordered ? 'ol' : 'ul';
      out.push(`<${tag}>` + items.map(it => {
        let text = it.join('\n');
        let box = '';
        const tm = text.match(/^\[([ xX])\]\s+/);
        if (tm) { box = tm[1] === ' ' ? '☐ ' : '☑ '; text = text.slice(tm[0].length); }
        const html = md(text);
        return '<li>' + box + (html.startsWith('<p>') && html.indexOf('<p>', 3) < 0 ? html.slice(3, -4) : html) + '</li>';
      }).join('') + `</${tag}>`);
      continue;
    }
    if (line.trim() === '') { flush(); i++; continue; }
    para.push(line);
    i++;
  }
  flush();
  return out.join('');
}
function inline(s) {
  return s.split(/(`+[^`\n]*?`+)/).map((seg, k) => k % 2
    ? '<code>' + esc(seg.replace(/^`+|`+$/g, '')) + '</code>'
    : fmtInline(esc(seg))).join('').replace(/\n/g, '<br>');
}
function fmtInline(t) {
  t = t.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (m, txt, url) =>
    /^(https?:|mailto:|#)/i.test(url) ? `<a href="${url}" target="_blank" rel="noopener noreferrer">${txt}</a>` : `${txt} <span class="faint">(${url})</span>`);
  t = t.replace(/\*\*(?=\S)([^*]+?)\*\*/g, '<strong>$1</strong>').replace(/__(?=\S)([^_]+?)__/g, '<strong>$1</strong>');
  t = t.replace(/(^|[^*\w])\*(?=\S)([^*\n]+?)\*(?!\w)/g, '$1<em>$2</em>');
  t = t.replace(/~~([^~]+)~~/g, '<del>$1</del>');
  return t;
}
const mdEl = (text, cls = '') => h('div', { class: 'md ' + cls, html: md(text) });

// ---------- Index the data ----------
const agents = D.agents || [];
const byId = new Map(agents.map(a => [a.id, a]));
const mainAgent = agents[0] || { id: 'main', title: 'Main agent', steps: [] };
for (const a of agents) {
  a.kids = agents.filter(c => c.parent === a.id && c !== a);
  a.steps.forEach((s, i) => { s.i = i; s.agent = a.id; s.ref = a.id + '#' + i; });
  a.stats = agentStats(a);
}
function depthOf(a) { let d = 0, p = a; while (p && p.parent && byId.get(p.parent) && d < 10) { p = byId.get(p.parent); d++; } return d; }
function* callsOf(a) { for (const s of a.steps) for (const p of s.parts) if (p.type === 'call') yield [p, s]; }
function agentStats(a) {
  let calls = 0, errors = 0, out = 0, peak = 0, thinking = 0, start = null, end = null, toolMs = 0, modelSteps = 0;
  for (const s of a.steps) {
    if (s.ts != null) { start = start == null ? s.ts : Math.min(start, s.ts); end = Math.max(end ?? s.ts, s.end_ts ?? s.ts); }
    if (s.kind === 'model') modelSteps++;
    if (s.usage) { out += s.usage.output; thinking += s.usage.thinking; peak = Math.max(peak, ctx(s.usage)); }
    for (const p of s.parts) {
      if (p.type !== 'call') continue;
      calls++;
      if (p.result?.error) errors++;
      if (p.result?.ms) toolMs += p.result.ms;
      if (p.result?.ts) end = Math.max(end ?? p.result.ts, p.result.ts);
    }
  }
  const turns = a.steps.filter(s => s.kind === 'prompt').length;
  return { calls, errors, out, thinking, peak, start, end, toolMs, modelSteps, turns };
}
function ctx(u) { return u ? u.input + u.cache_read + u.cache_write : 0; }
const stepHasError = s => s.parts.some(p => p.type === 'call' && p.result?.error);
function stepText(s) {
  if (s._text) return s._text;
  const bits = [];
  for (const p of s.parts) {
    if (p.type === 'text' || p.type === 'thinking') bits.push(p.text);
    else if (p.type === 'call') { bits.push(p.name, p.summary, p.target, JSON.stringify(p.input)); if (p.result) bits.push(p.result.text, p.result.stderr || ''); }
  }
  return (s._text = bits.join('\n').toLowerCase());
}
const totals = (() => {
  const t = { calls: 0, errors: 0, out: 0, start: null, end: null, toolMs: 0, modelSteps: 0 };
  for (const a of agents) {
    const s = a.stats;
    t.calls += s.calls; t.errors += s.errors; t.out += s.out; t.toolMs += s.toolMs; t.modelSteps += s.modelSteps;
    if (s.start != null) t.start = t.start == null ? s.start : Math.min(t.start, s.start);
    if (s.end != null) t.end = Math.max(t.end ?? s.end, s.end);
  }
  t.turns = mainAgent.stats.turns;
  t.peak = mainAgent.stats.peak;
  t.models = [...new Set(agents.flatMap(a => a.steps.map(s => s.model)).filter(Boolean))];
  t.active = (mainAgent.turns || []).reduce((sum, x) => sum + x.ms, 0) || null;
  return t;
})();

// ---------- Tool kinds ----------
function toolKind(name) {
  const n = String(name).toLowerCase().split('__').pop();
  if (/^(bash|shell|exec_command|shell_command|local_shell|powershell|run_command|bashoutput)$/.test(n)) return 'shell';
  if (/^(edit|multiedit|write|notebookedit|apply_patch|str_replace_editor|create_file|write_file|edit_file|str_replace)$/.test(n)) return 'edit';
  if (/^(read|read_file|view|view_file|notebookread)$/.test(n)) return 'read';
  if (/^(grep|glob|ls|list_dir|find|rg|search_files|file_search)$/.test(n)) return 'search';
  if (/^(agent|task|spawn_agent)$/.test(n)) return 'agent';
  if (/todo/.test(n) || n === 'update_plan') return 'todo';
  if (/web|fetch|browse/.test(n)) return 'web';
  return 'other';
}
const ICON = { shell: '$', edit: '✎', read: '◱', search: '⌕', agent: '◈', todo: '☑', web: '◍', other: '⚙' };
const shortName = n => String(n).split('__').pop();
function filePaths(call) {
  const i = call.input || {};
  const out = [];
  const p = i.file_path || i.path || i.notebook_path;
  if (typeof p === 'string') out.push(p);
  const raw = typeof i === 'string' ? i : (typeof i.input === 'string' ? i.input : typeof i.patch === 'string' ? i.patch : '');
  for (const m of raw.matchAll(/^\*\*\* (?:Update|Add|Delete) File: (.+)$/gm)) out.push(m[1].trim());
  return out;
}

// ---------- State ----------
const ALL_SHOW = { prompt: true, reply: true, thinking: true, call: true, result: true, system: true };
const PRESETS = {
  all: { label: 'Everything', show: ALL_SHOW },
  conversation: { label: 'Conversation', show: { prompt: true, reply: true } },
  replies: { label: 'Agent replies', show: { reply: true } },
  reasoning: { label: 'Reasoning', show: { prompt: true, thinking: true, reply: true, call: true } },
  tools: { label: 'Tool calls', show: { call: true, result: true } },
};
const KINDS = [
  ['prompt', 'Prompts', 'var(--prompt)'], ['reply', 'Replies', 'var(--fg)'], ['thinking', 'Thinking', 'var(--think)'],
  ['call', 'Tools', 'var(--tool)'], ['result', 'Results', 'var(--tool)'], ['system', 'System', 'var(--sys)'],
];
const S = {
  tab: 'overview',
  agent: byId.has(D.focus_agent) ? D.focus_agent : mainAgent.id,
  show: { ...ALL_SHOW, ...store.get('show', {}) },
  thinkOpen: store.get('thinkOpen', false),
  tools: new Set(),
  errorsOnly: false,
  q: '',
  sel: null,
  collapsed: false,
  inspector: store.get('inspector', true),
  tjLeft: store.get('tjLeft', 260),
  tjRight: store.get('tjRight', 340),
  wfLeft: store.get('wfLeftPx', 380),
  wfInspW: store.get('wfInspW', 380),
  wfInsp: store.get('wfInsp', true),
};
if (D.focus_agent && byId.has(D.focus_agent)) S.tab = 'trajectory';

function partVisible(p, s) {
  if (s.kind === 'prompt') return S.show.prompt;
  if (s.kind === 'system') return S.show.system;
  if (p.type === 'text') return S.show.reply;
  if (p.type === 'thinking') return S.show.thinking;
  if (p.type === 'call') {
    if (!S.show.call) return false;
    if (S.tools.size && !S.tools.has(p.name)) return false;
    if (S.errorsOnly && !p.result?.error) return false;
    return true;
  }
  return true;
}
function stepVisible(s) {
  if ((S.errorsOnly || S.tools.size) && s.kind === 'model') {
    if (!s.parts.some(p => p.type === 'call' && partVisible(p, s))) return false;
  } else if (S.errorsOnly || S.tools.size) {
    return false;
  }
  if (S.q && !stepText(s).includes(S.q)) return false;
  return s.parts.some(p => partVisible(p, s));
}
function presetOn() {
  for (const [k, p] of Object.entries(PRESETS)) {
    if (KINDS.every(([key]) => !!p.show[key] === !!S.show[key])) return k;
  }
  return null;
}

// ---------- Layout ----------
let views = {};
function renderShell() {
  app.innerHTML = '';
  const title = D.title || shortTitle();
  const top = h('header', { class: 'top' },
    h('div', { class: 'brand' },
      h('span', { class: 'chip client', text: D.client }),
      h('span', { class: 'title', title, text: title })),
    h('div', { class: 'tabs', role: 'tablist' },
      tabBtn('overview', 'Overview', '1'),
      tabBtn('trajectory', 'Trajectory', '2'),
      tabBtn('waterfall', 'Waterfall', '3')),
    h('button', { class: 'iconbtn', title: 'Theme', onclick: cycleTheme, text: 'Theme' }),
    h('button', { class: 'iconbtn', title: 'Keyboard shortcuts (?)', onclick: showHelp, text: '?' }));
  views.overview = h('main', { class: 'view', id: 'ov' });
  views.trajectory = h('main', { class: 'view', id: 'tj', style: { overflow: 'hidden' } });
  views.waterfall = h('main', { class: 'view', id: 'wf', style: { overflow: 'hidden' } });
  app.append(top, views.overview, views.trajectory, views.waterfall);
  renderOverview();
  renderTrajectory();
  renderWaterfall();
  setTab(S.tab);
}
function shortTitle() {
  const first = mainAgent.steps.find(s => s.kind === 'prompt');
  return first ? firstLine(first.parts[0]?.text, 80) : (D.session_id || 'Session');
}
function tabBtn(id, label, key) {
  return h('button', { role: 'tab', 'data-tab': id, title: `${label} (${key})`, onclick: () => setTab(id), text: label });
}
function setTab(id) {
  S.tab = id;
  for (const [k, v] of Object.entries(views)) v.hidden = k !== id;
  document.querySelectorAll('[data-tab]').forEach(b => b.setAttribute('aria-selected', b.dataset.tab === id));
  if (id === 'trajectory') requestAnimationFrame(drawRibbon);
  if (id === 'waterfall') requestAnimationFrame(() => { drawWfMinimap(); updateWfBrush(); });
}
function cycleTheme() {
  const order = ['auto', 'light', 'dark'];
  const next = order[(order.indexOf(store.get('theme', 'auto')) + 1) % 3];
  store.set('theme', next);
  applyTheme();
  toast('Theme: ' + next);
}
function applyTheme() {
  const t = store.get('theme', 'auto');
  if (t === 'auto') document.documentElement.removeAttribute('data-theme');
  else document.documentElement.setAttribute('data-theme', t);
}

// Draggable pane resizer (supports pixel or percentage splits, double-click to reset).
function attachResizer(handle, opts) {
  let startX = 0, startVal = 0;
  handle.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    startX = e.clientX;
    startVal = opts.get();
    document.body.classList.add('resizing');
    handle.classList.add('dragging');
  });
  handle.addEventListener('pointermove', e => {
    if (!handle.classList.contains('dragging')) return;
    const dx = e.clientX - startX;
    const raw = opts.unit === '%'
      ? startVal + (dx / Math.max(1, opts.container().clientWidth)) * 100
      : startVal + (opts.reverse ? -dx : dx);
    const val = Math.max(opts.min, Math.min(opts.max, raw));
    opts.set(val);
    if (opts.onDrag) opts.onDrag(val);
  });
  const end = e => {
    if (!handle.classList.contains('dragging')) return;
    handle.classList.remove('dragging');
    document.body.classList.remove('resizing');
    try { handle.releasePointerCapture(e.pointerId); } catch {}
    if (opts.onEnd) opts.onEnd(opts.get());
  };
  handle.addEventListener('pointerup', end);
  handle.addEventListener('pointercancel', end);
  handle.addEventListener('dblclick', () => {
    opts.set(opts.def);
    if (opts.onDrag) opts.onDrag(opts.def);
    if (opts.onEnd) opts.onEnd(opts.def);
    toast('Pane width reset');
  });
}

// ---------- Overview ----------
function renderOverview() {
  const v = views.overview;
  v.innerHTML = '';
  const ov = h('div', { class: 'ov' });
  v.append(ov);

  const span = totals.start != null && totals.end != null ? totals.end - totals.start : null;
  ov.append(h('section', { class: 'panel' },
    h('div', { class: 'meta-line' },
      D.cwd && h('span', {}, 'cwd ', h('b', { class: 'mono', text: D.cwd })),
      D.git_branch && h('span', {}, 'branch ', h('b', { text: D.git_branch })),
      totals.models.length && h('span', {}, 'model ', h('b', { text: totals.models.join(', ') })),
      totals.start && h('span', {}, 'started ', h('b', { text: fmtDate(totals.start) })),
      h('span', {}, 'session ', h('b', { class: 'mono', text: D.session_id })),
      h('span', { class: 'mono faint', title: 'Log file', text: D.log_path }))));

  const kpi = (label, value, bad, title) => h('div', { class: 'kpi' + (bad ? ' bad' : ''), title: title || '' },
    h('div', { class: 'v', text: value }), h('div', { class: 'l', text: label }));
  ov.append(h('section', { class: 'kpis' },
    kpi('Wall time', fmtMs(span), false, 'First to last event'),
    totals.active && kpi('Working time', fmtMs(totals.active), false, 'Sum of turn durations'),
    kpi('Turns', totals.turns),
    kpi('Model steps', totals.modelSteps),
    kpi('Tool calls', totals.calls),
    kpi('Failed calls', totals.errors, totals.errors > 0),
    kpi('Subagents', agents.length - 1),
    kpi('Output tokens', fmtTok(totals.out)),
    kpi('Peak context', fmtTok(totals.peak)),
    kpi('Tool time', fmtMs(totals.toolMs)),
    D.cost_usd != null && kpi('Cost', '$' + D.cost_usd.toFixed(2))));

  ov.append(aiPanel());
  const gantt = ganttPanel();
  if (gantt) ov.append(gantt);
  ov.append(turnsPanel());
  ov.append(h('div', { class: 'cols' }, toolsPanel(), filesPanel()));
  const ctxp = contextPanel();
  const errs = errorsPanel();
  ov.append(h('div', { class: 'cols' }, ctxp, errs));
  if (agents.length > 1) ov.append(agentsPanel());
}

function refBtn(ref) {
  const clean = String(ref).replace(/^\[|\]$/g, '');
  return h('button', { class: 'ref', title: 'Show step', text: clean, onclick: () => jumpTo(clean) });
}
function aiPanel() {
  const s = D.ai_summary;
  const p = h('section', { class: 'panel ai' }, h('h2', { text: 'AI summary' }));
  if (!s) {
    p.append(h('div', { class: 'cta' },
      h('span', {}, 'No AI summary yet. In dancefloor, select this session and press ', h('kbd', { text: 'S' }), '.'),
    ));
    p.append(h('div', { class: 'note', text: 'It runs claude -p once and keeps the result.' }));
    return p;
  }
  if (s.log_bytes != null && s.log_bytes < D.log_bytes) {
    p.append(h('div', { class: 'warn', text: `The log grew since this summary (${fmtDate(s.created_ms)}). Press S to refresh it.` }));
  }
  const oc = s.outcome || 'unclear';
  p.append(h('div', { class: 'meta-line' },
    h('span', { class: 'outcome chip ' + (oc === 'failed' ? 'err' : ''), text: oc }),
    s.model && h('span', { text: 'by ' + s.model }),
    s.created_ms && h('span', { text: fmtDate(s.created_ms) })));
  p.append(mdEl(s.summary || ''));
  const list = (title, items) => {
    if (!items?.length) return null;
    return h('div', {}, h('h2', { text: title, style: { marginTop: '12px' } }),
      h('ul', {}, items.map(it => h('li', {}, h('span', { html: inline(it.text || '') }), (it.steps || []).slice(0, 6).map(refBtn)))));
  };
  p.append(list('Findings', s.findings), list('Decisions', s.decisions), list('Problems', s.problems), list('Open items', s.open_items));
  return p;
}

function finalReply(agent, turn) {
  const steps = agent.steps.filter(s => s.turn === turn && s.kind === 'model');
  for (let i = steps.length - 1; i >= 0; i--) {
    const parts = steps[i].parts.filter(p => p.type === 'text');
    if (parts.length) return { text: parts.map(p => p.text).join('\n\n'), step: steps[i] };
  }
  return null;
}
function clipBox(text) {
  const body = mdEl(text, 'clip');
  const wrap = h('div', {}, body);
  requestAnimationFrame(() => {
    if (body.scrollHeight > body.clientHeight + 4) {
      const btn = h('button', { class: 'linkbtn', text: 'Show more', onclick: () => { body.classList.toggle('open'); btn.textContent = body.classList.contains('open') ? 'Show less' : 'Show more'; } });
      wrap.append(btn);
    } else body.classList.add('open');
  });
  return wrap;
}
function turnsPanel() {
  const a = mainAgent;
  const p = h('section', { class: 'panel' }, h('h2', { text: `Turns · ${a.stats.turns}` }));
  const prompts = a.steps.filter(s => s.kind === 'prompt');
  if (!prompts.length) { p.append(h('div', { class: 'muted', text: 'No prompts in this log.' })); return p; }
  const turnMs = new Map((a.turns || []).map(t => [t.turn, t.ms]));
  for (const pr of prompts) {
    const t = pr.turn;
    const steps = a.steps.filter(s => s.turn === t);
    let calls = 0, errors = 0, out = 0;
    for (const s of steps) { if (s.usage) out += s.usage.output; for (const x of s.parts) if (x.type === 'call') { calls++; if (x.result?.error) errors++; } }
    const last = steps[steps.length - 1];
    const ms = turnMs.get(t) ?? ((last?.end_ts ?? last?.ts) - pr.ts);
    const reply = finalReply(a, t);
    p.append(h('div', { class: 'turn' },
      h('div', { class: 'n' }, 'T' + t, h('small', { text: fmtTime(pr.ts) }), h('small', { text: fmtMs(ms) })),
      h('div', {},
        h('div', { class: 'qa' },
          h('div', { class: 'q' }, h('div', { class: 'lbl' }, 'Prompt'), clipBox(pr.parts[0]?.text || '')),
          h('div', { class: 'a' }, h('div', { class: 'lbl' }, 'Final reply'),
            reply ? clipBox(reply.text) : h('div', { class: 'muted', text: 'No reply text.' }))),
        h('div', { class: 'meta-line', style: { marginTop: '6px' } },
          h('span', { text: plural(steps.filter(s => s.kind === 'model').length, 'step') }),
          h('span', { text: plural(calls, 'call') }),
          errors ? h('span', { class: 'err-fg', text: plural(errors, 'error') }) : null,
          h('span', { text: fmtTok(out) + ' out' }),
          h('button', { class: 'linkbtn', text: 'Open turn →', onclick: () => jumpTo(pr.ref) })))));
  }
  return p;
}

function toolsPanel() {
  const by = new Map();
  for (const a of agents) for (const [c] of callsOf(a)) {
    const r = by.get(c.name) || { name: c.name, n: 0, err: 0, ms: 0 };
    r.n++; if (c.result?.error) r.err++; r.ms += c.result?.ms || 0;
    by.set(c.name, r);
  }
  const rows = [...by.values()].sort((x, y) => y.n - x.n);
  const max = Math.max(1, ...rows.map(r => r.n));
  const p = h('section', { class: 'panel' }, h('h2', { text: `Tools · ${totals.calls} calls` }));
  if (!rows.length) { p.append(h('div', { class: 'muted', text: 'No tool calls.' })); return p; }
  p.append(h('table', { class: 'grid' },
    h('thead', {}, h('tr', {}, h('th', { text: 'Tool' }), h('th', { text: '' }), h('th', { class: 'num', text: 'Calls' }), h('th', { class: 'num', text: 'Failed' }), h('th', { class: 'num', text: 'Avg' }))),
    h('tbody', {}, rows.map(r => h('tr', { class: 'click', title: 'Show these calls', onclick: () => { S.tools = new Set([r.name]); S.errorsOnly = false; setTab('trajectory'); refreshStream(); } },
      h('td', {}, h('span', { class: 'faint', text: ICON[toolKind(r.name)] + ' ' }), shortName(r.name)),
      h('td', { style: { width: '35%' } }, h('div', { style: { display: 'flex', gap: '1px' } },
        h('div', { class: 'bar', style: { width: ((r.n - r.err) / max * 100) + '%' } }),
        r.err ? h('div', { class: 'bar err', style: { width: (r.err / max * 100) + '%' } }) : null)),
      h('td', { class: 'num', text: r.n }),
      h('td', { class: 'num' + (r.err ? ' err-fg' : ''), text: r.err || '' }),
      h('td', { class: 'num', text: fmtMs(r.ms / r.n) }))))));
  return p;
}
function filesPanel() {
  const by = new Map();
  for (const a of agents) for (const [c] of callsOf(a)) {
    const kind = toolKind(c.name);
    if (kind !== 'edit' && kind !== 'read') continue;
    for (const f of filePaths(c)) {
      const r = by.get(f) || { f, edits: 0, reads: 0, err: 0 };
      if (kind === 'edit') r.edits++; else r.reads++;
      if (c.result?.error) r.err++;
      by.set(f, r);
    }
  }
  const rows = [...by.values()].sort((x, y) => (y.edits - x.edits) || (y.reads - x.reads)).slice(0, 40);
  const p = h('section', { class: 'panel' }, h('h2', { text: `Files touched · ${by.size}` }));
  if (!rows.length) { p.append(h('div', { class: 'muted', text: 'No file reads or edits.' })); return p; }
  const cwd = (D.cwd || '').replace(/\/$/, '') + '/';
  p.append(h('table', { class: 'grid' },
    h('thead', {}, h('tr', {}, h('th', { text: 'File' }), h('th', { class: 'num', text: 'Edits' }), h('th', { class: 'num', text: 'Reads' }))),
    h('tbody', {}, rows.map(r => h('tr', { class: 'click', title: 'Find calls on this file', onclick: () => searchFor(r.f) },
      h('td', { class: 'mono', style: { wordBreak: 'break-all' } }, r.f.startsWith(cwd) ? r.f.slice(cwd.length) : r.f),
      h('td', { class: 'num', text: r.edits || '' }),
      h('td', { class: 'num', text: r.reads || '' }))))));
  return p;
}
function errorsPanel() {
  const rows = [];
  for (const a of agents) for (const [c, s] of callsOf(a)) if (c.result?.error) rows.push([c, s, a]);
  const p = h('section', { class: 'panel' }, h('h2', { text: `Failed calls · ${rows.length}` }));
  if (!rows.length) { p.append(h('div', { class: 'muted', text: 'No failed calls.' })); return p; }
  p.append(h('table', { class: 'grid' }, h('tbody', {}, rows.slice(0, 60).map(([c, s, a]) => h('tr', { class: 'click', onclick: () => jumpTo(s.ref) },
    h('td', { class: 'nowrap' }, shortName(c.name), agents.length > 1 ? h('div', { class: 'faint', text: a.id === mainAgent.id ? 'main' : a.title }) : null),
    h('td', {}, h('div', { class: 'mono ellipsis', style: { maxWidth: '360px' }, text: c.summary || c.target }),
      h('div', { class: 'err-fg mono', style: { fontSize: '12px' }, text: firstLine(c.result.stderr || c.result.text, 160) })))))));
  if (rows.length > 60) p.append(h('div', { class: 'note', text: `${rows.length - 60} more. Use Errors only in Trajectory.` }));
  return p;
}
function contextPanel() {
  const a = mainAgent;
  const pts = [];
  a.steps.forEach(s => { if (s.usage && ctx(s.usage)) pts.push([s.i, ctx(s.usage), s]); });
  const p = h('section', { class: 'panel' }, h('h2', { text: 'Context window · main agent' }));
  if (pts.length < 2) { p.append(h('div', { class: 'muted', text: 'Not enough usage data.' })); return p; }
  const W = 600, H = 160, pad = 28;
  const maxY = Math.max(...pts.map(x => x[1]));
  const n = a.steps.length;
  const X = i => pad + (i / Math.max(1, n - 1)) * (W - pad - 6);
  const Y = v => H - 18 - (v / maxY) * (H - 30);
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', `0 0 ${W} ${H}`);
  const el = (tag, attrs) => { const e = document.createElementNS(ns, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; };
  for (const frac of [0.5, 1]) {
    svg.append(el('line', { x1: pad, x2: W, y1: Y(maxY * frac), y2: Y(maxY * frac), stroke: 'var(--line)' }));
    const t = el('text', { x: 0, y: Y(maxY * frac) + 3 }); t.textContent = fmtTok(maxY * frac); svg.append(t);
  }
  a.steps.filter(s => s.label === 'compact').forEach(s => {
    svg.append(el('line', { x1: X(s.i), x2: X(s.i), y1: 8, y2: H - 18, stroke: 'var(--sys)', 'stroke-dasharray': '3 3' }));
  });
  const line = pts.map(([i, v]) => `${X(i).toFixed(1)},${Y(v).toFixed(1)}`).join(' ');
  svg.append(el('polygon', { points: `${X(pts[0][0])},${H - 18} ${line} ${X(pts[pts.length - 1][0])},${H - 18}`, fill: 'var(--accent)', opacity: 0.12 }));
  svg.append(el('polyline', { points: line, fill: 'none', stroke: 'var(--accent)', 'stroke-width': 1.6 }));
  const step = Math.max(1, Math.floor(pts.length / 300));
  pts.forEach(([i, v, s], k) => {
    if (k % step) return;
    const c = el('circle', { cx: X(i), cy: Y(v), r: 6, fill: 'transparent', style: 'cursor:pointer' });
    const tt = el('title', {}); tt.textContent = `${s.ref} · ${fmtTok(v)} tokens · ${fmtTime(s.ts)}`; c.append(tt);
    c.addEventListener('click', () => jumpTo(s.ref));
    svg.append(c);
  });
  const xl = el('text', { x: pad, y: H - 4 }); xl.textContent = 'step 0'; svg.append(xl);
  const xr = el('text', { x: W - 60, y: H - 4 }); xr.textContent = 'step ' + (n - 1); svg.append(xr);
  p.append(svg, h('div', { class: 'legend' }, h('span', {}, h('i', { style: { background: 'var(--accent)' } }), 'tokens in context'),
    h('span', {}, h('i', { style: { background: 'var(--sys)' } }), 'compaction')));
  return p;
}
function agentsPanel() {
  const p = h('section', { class: 'panel' }, h('h2', { text: `Subagents · ${agents.length - 1}` }));
  const rows = agents.slice(1);
  p.append(h('table', { class: 'grid' },
    h('thead', {}, h('tr', {}, h('th', { text: 'Agent' }), h('th', { text: 'Type' }), h('th', { class: 'num', text: 'Steps' }), h('th', { class: 'num', text: 'Calls' }), h('th', { class: 'num', text: 'Failed' }), h('th', { class: 'num', text: 'Out' }), h('th', { class: 'num', text: 'Time' }))),
    h('tbody', {}, rows.map(a => h('tr', { class: 'click', onclick: () => { selectAgent(a.id); setTab('trajectory'); } },
      h('td', {}, '  '.repeat(Math.max(0, depthOf(a) - 1)), a.title, h('div', { class: 'faint mono', style: { fontSize: '11px' }, text: a.model || '' })),
      h('td', { text: a.agent_type || '' }),
      h('td', { class: 'num', text: a.stats.modelSteps }),
      h('td', { class: 'num', text: a.stats.calls }),
      h('td', { class: 'num' + (a.stats.errors ? ' err-fg' : ''), text: a.stats.errors || '' }),
      h('td', { class: 'num', text: fmtTok(a.stats.out) }),
      h('td', { class: 'num', text: a.stats.start != null ? fmtMs(a.stats.end - a.stats.start) : '–' }))))));
  return p;
}

// Agent timeline with idle gaps squeezed.
function ganttPanel() {
  const GAP = 20000;
  const lanes = [];
  const order = [];
  const walk = a => { order.push(a); a.kids.forEach(walk); };
  walk(mainAgent);
  agents.forEach(a => { if (!order.includes(a)) order.push(a); });
  const all = [];
  for (const a of order) {
    const segs = [];
    let ready = null;
    for (const s of a.steps) {
      if (s.ts == null) continue;
      if (s.kind === 'prompt') { segs.push({ t0: s.ts, t1: s.ts, kind: 'prompt', s }); ready = s.ts; continue; }
      if (s.kind !== 'model') continue;
      const end = s.end_ts ?? s.ts;
      let start = ready != null && s.ts - ready < 10 * 60000 ? Math.min(ready, s.ts) : s.ts;
      segs.push({ t0: start, t1: Math.max(end, start + 50), kind: 'model', s });
      ready = end;
      for (const p of s.parts) {
        if (p.type !== 'call' || !p.result?.ts) continue;
        segs.push({ t0: end, t1: Math.max(p.result.ts, end + 50), kind: p.result.error ? 'error' : 'tool', s, call: p });
        ready = Math.max(ready, p.result.ts);
      }
    }
    if (segs.length) { lanes.push({ a, segs }); all.push(...segs.filter(x => x.kind !== 'prompt')); }
  }
  if (!all.length) return null;
  all.sort((x, y) => x.t0 - y.t0);
  const merged = [];
  for (const x of all) {
    const last = merged[merged.length - 1];
    if (last && x.t0 <= last[1] + GAP) last[1] = Math.max(last[1], x.t1);
    else merged.push([x.t0, x.t1]);
  }
  let v = 0;
  const map = merged.map(([a, b], k) => { const r = { a, b, v }; v += b - a + (k < merged.length - 1 ? GAP : 0); return r; });
  const total = v || 1;
  const vx = t => {
    let lo = 0, hi = map.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (map[mid].a <= t) lo = mid; else hi = mid - 1; }
    const m = map[lo];
    if (t <= m.a) return m.v;
    if (t <= m.b) return m.v + (t - m.a);
    return m.v + (m.b - m.a) + Math.min(t - m.b, GAP);
  };
  const W = 1000, LH = 16;
  const ns = 'http://www.w3.org/2000/svg';
  const el = (tag, attrs) => { const e = document.createElementNS(ns, tag); for (const [k, val] of Object.entries(attrs)) e.setAttribute(k, val); return e; };
  const p = h('section', { class: 'panel' },
    h('div', { style: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '8px' } },
      h('h2', { text: 'Timeline', style: { margin: 0 } }),
      h('button', { class: 'linkbtn', text: 'Open Waterfall trace →', onclick: () => setTab('waterfall') })));
  const grid = h('div', { class: 'gantt' });
  const color = { model: 'var(--think)', tool: 'var(--tool)', error: 'var(--err)', prompt: 'var(--prompt)' };
  for (const { a, segs } of lanes.slice(0, 40)) {
    grid.append(h('div', { class: 'lane-l ellipsis', title: a.title, onclick: () => { selectAgent(a.id); setTab('trajectory'); } },
      '· '.repeat(depthOf(a)), a.id === mainAgent.id ? 'Main agent' : a.title));
    const svg = el('svg', { viewBox: `0 0 ${W} ${LH}`, preserveAspectRatio: 'none', height: LH });
    svg.append(el('rect', { x: 0, y: LH / 2 - 0.5, width: W, height: 1, fill: 'var(--line)' }));
    for (let k = 0; k < map.length - 1; k++) {
      const gx = (map[k].v + map[k].b - map[k].a) / total * W;
      svg.append(el('rect', { x: gx, y: 0, width: Math.max(1, GAP / total * W), height: LH, fill: 'var(--sunk)' }));
    }
    for (const sg of segs) {
      const x0 = vx(sg.t0) / total * W, x1 = vx(sg.t1) / total * W;
      const r = el('rect', sg.kind === 'prompt'
        ? { x: x0 - 1, y: 0, width: 2.5, height: LH, fill: color.prompt }
        : { x: x0, y: sg.kind === 'model' ? 3 : 5, width: Math.max(1.2, x1 - x0), height: sg.kind === 'model' ? LH - 6 : LH - 10, fill: color[sg.kind], rx: 1.5 });
      const t = el('title', {});
      t.textContent = sg.kind === 'prompt' ? `Prompt · ${fmtTime(sg.t0)}`
        : sg.call ? `${shortName(sg.call.name)} · ${fmtMs(sg.t1 - sg.t0)}${sg.call.result?.error ? ' · failed' : ''}\n${firstLine(sg.call.summary || sg.call.target, 90)}`
          : `Model step ${sg.s.i} · ${fmtMs(sg.t1 - sg.t0)}`;
      r.append(t);
      r.addEventListener('click', () => jumpTo(sg.s.ref));
      svg.append(r);
    }
    grid.append(svg);
  }
  p.append(grid);
  p.append(h('div', { class: 'legend' },
    h('span', {}, h('i', { style: { background: 'var(--prompt)' } }), 'prompt'),
    h('span', {}, h('i', { style: { background: 'var(--think)' } }), 'model working'),
    h('span', {}, h('i', { style: { background: 'var(--tool)' } }), 'tool running'),
    h('span', {}, h('i', { style: { background: 'var(--err)' } }), 'failed tool'),
    h('span', {}, h('i', { style: { background: 'var(--sunk)', border: '1px solid var(--line)' } }), `idle gap over ${GAP / 1000}s, squeezed`),
    lanes.length > 40 ? h('span', { text: `${lanes.length - 40} agents not shown` }) : null));
  return p;
}

// ---------- Trajectory ----------
let tj = {};
function renderTrajectory() {
  const v = views.trajectory;
  v.innerHTML = '';
  tj.root = h('div', { class: 'tj' + (S.inspector ? '' : ' no-insp') });
  tj.root.style.setProperty('--tj-left', S.tjLeft + 'px');
  tj.root.style.setProperty('--tj-right', S.tjRight + 'px');
  tj.outline = h('nav', { class: 'outline' });
  const outResizer = h('div', { class: 'resizer tj-out-resizer', title: 'Drag to resize outline (double-click to reset)' });
  tj.toolbar = h('div', { class: 'toolbar' });
  tj.ribbon = h('canvas', { class: 'ribbon', height: 14, title: 'Map of the steps. Click to jump.' });
  tj.stream = h('div', { class: 'stream', tabindex: -1 });
  const inspResizer = h('div', { class: 'resizer tj-insp-resizer', title: 'Drag to resize inspector (double-click to reset)' });
  tj.insp = h('aside', { class: 'insp' });
  tj.root.append(tj.outline, outResizer, h('section', { class: 'stream-wrap' }, tj.toolbar, tj.ribbon, tj.stream), inspResizer, tj.insp);
  v.append(tj.root);
  attachResizer(outResizer, {
    get: () => S.tjLeft,
    set: val => { S.tjLeft = Math.round(val); tj.root.style.setProperty('--tj-left', S.tjLeft + 'px'); },
    onDrag: () => drawRibbon(),
    onEnd: val => store.set('tjLeft', Math.round(val)),
    min: 160, max: 520, def: 260,
  });
  attachResizer(inspResizer, {
    reverse: true,
    get: () => S.tjRight,
    set: val => { S.tjRight = Math.round(val); tj.root.style.setProperty('--tj-right', S.tjRight + 'px'); },
    onDrag: () => drawRibbon(),
    onEnd: val => store.set('tjRight', Math.round(val)),
    min: 220, max: 680, def: 340,
  });
  tj.ribbon.addEventListener('click', e => {
    const list = tj.visible || [];
    if (!list.length) return;
    const k = Math.floor(e.offsetX / tj.ribbon.clientWidth * list.length);
    const s = list[Math.max(0, Math.min(list.length - 1, k))];
    if (s) { select(s, true); }
  });
  renderToolbar();
  renderOutline();
  refreshStream();
  renderInspector();
}

function renderToolbar() {
  const tb = tj.toolbar;
  tb.innerHTML = '';
  const cur = presetOn();
  const presets = h('div', { class: 'grp' }, Object.entries(PRESETS).map(([k, p]) =>
    h('button', { class: 'toggle preset' + (cur === k ? ' on' : ''), text: p.label, onclick: () => { S.show = { ...p.show }; S.thinkOpen = k === 'reasoning' ? true : S.thinkOpen; saveFilters(); refreshAll(); } })));
  const kinds = h('div', { class: 'grp' }, KINDS.map(([k, label, c]) =>
    h('button', { class: 'toggle' + (S.show[k] ? ' on' : ''), style: { '--c': c }, title: `Show ${label.toLowerCase()}`, onclick: () => { S.show[k] = !S.show[k]; saveFilters(); refreshAll(); } },
      h('span', { class: 'dot' }), label)));
  const names = [...new Set(agents.flatMap(a => [...callsOf(a)].map(([c]) => c.name)))].sort();
  const toolSel = h('select', { class: 'tsel', title: 'Only this tool', onchange: e => { S.tools = e.target.value ? new Set([e.target.value]) : new Set(); refreshAll(); } },
    h('option', { value: '', text: 'All tools' }), names.map(n => h('option', { value: n, text: shortName(n), selected: S.tools.has(n) })));
  const errBtn = h('button', { class: 'toggle' + (S.errorsOnly ? ' on' : ''), style: { '--c': 'var(--err)' }, title: 'Only failed calls (e jumps)', onclick: () => { S.errorsOnly = !S.errorsOnly; refreshAll(); } },
    h('span', { class: 'dot' }), 'Errors only');
  const q = h('input', { type: 'search', placeholder: 'Search steps  /', value: S.q, 'aria-label': 'Search steps' });
  let timer;
  q.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(() => { S.q = q.value.trim().toLowerCase(); refreshStream(); renderOutline(); }, 160); });
  q.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); moveSel(e.shiftKey ? -1 : 1); } if (e.key === 'Escape') { q.value = ''; S.q = ''; refreshStream(); q.blur(); } });
  tj.search = q;
  tj.count = h('span', { class: 'cnt' });
  const tools = h('div', { class: 'grp' },
    h('button', { class: 'iconbtn' + (S.thinkOpen ? ' on' : ''), title: 'Open all thinking (t)', text: 'Expand thinking', onclick: () => { S.thinkOpen = !S.thinkOpen; store.set('thinkOpen', S.thinkOpen); refreshAll(); } }),
    h('button', { class: 'iconbtn', title: 'Copy the visible steps as Markdown', text: 'Copy view', onclick: () => copy(viewMarkdown(), 'View copied as Markdown') }),
    h('button', { class: 'iconbtn' + (S.inspector ? ' on' : ''), title: 'Inspector (i)', text: 'Inspector', onclick: toggleInspector }));
  tb.append(presets, h('span', { class: 'sep' }), kinds, h('span', { class: 'sep' }), toolSel, errBtn,
    h('label', { class: 'search' }, h('span', { class: 'faint', text: '⌕' }), q, tj.count), tools);
}
function saveFilters() { store.set('show', S.show); }
function refreshAll() { renderToolbar(); refreshStream(); renderOutline(); }
function toggleInspector() {
  S.inspector = !S.inspector;
  store.set('inspector', S.inspector);
  tj.root.classList.toggle('no-insp', !S.inspector);
  tj.root.classList.toggle('insp-open', S.inspector);
  renderToolbar();
}

function renderOutline() {
  const o = tj.outline;
  o.innerHTML = '';
  o.append(h('h3', { text: 'Agents' }));
  const row = (a, depth) => {
    o.append(h('div', { class: 'agent-row' + (a.id === S.agent ? ' on' : ''), style: { paddingLeft: (12 + depth * 14) + 'px' }, title: a.title, onclick: () => selectAgent(a.id) },
      h('span', { class: 'faint', text: depth ? '↳' : '●' }),
      h('span', { class: 'ellipsis', text: a.id === mainAgent.id ? 'Main agent' : a.title }),
      h('span', { class: 'cnt' }, a.stats.errors ? h('span', { class: 'err-fg', text: a.stats.errors + '✗ ' }) : null, String(a.stats.modelSteps))));
    if (depth < 8) a.kids.forEach(k => row(k, depth + 1));
  };
  row(mainAgent, 0);
  agents.filter(a => a !== mainAgent && !byId.get(a.parent)).forEach(a => row(a, 1));
  const a = byId.get(S.agent);
  const prompts = a.steps.filter(s => s.kind === 'prompt');
  if (prompts.length) {
    o.append(h('h3', { text: 'Turns' }));
    const curTurn = S.sel && S.sel.agent === a.id ? S.sel.turn : null;
    for (const p of prompts) {
      o.append(h('div', { class: 'turn-row' + (curTurn === p.turn ? ' on' : ''), title: firstLine(p.parts[0]?.text, 300), onclick: () => jumpTo(p.ref) },
        h('span', { class: 'tn', text: p.turn }), h('span', { class: 'tx ellipsis', text: firstLine(p.parts[0]?.text, 80) })));
    }
  } else if (a !== mainAgent) {
    const parent = byId.get(a.parent);
    o.append(h('h3', { text: 'Started by' }));
    o.append(h('div', { class: 'turn-row', onclick: () => { const s = findSpawn(a); if (s) jumpTo(s.ref); else selectAgent(parent?.id || mainAgent.id); } },
      h('span', { class: 'tx', text: parent ? (parent === mainAgent ? 'Main agent' : parent.title) : 'unknown' })));
  }
}
function findSpawn(a) {
  if (!a.spawn_call && !a.parent) return null;
  for (const p of agents) for (const [c, s] of callsOf(p)) if (c.child === a.id || (a.spawn_call && c.id === a.spawn_call)) return s;
  return null;
}
function selectAgent(id) {
  if (!byId.has(id)) return;
  S.agent = id;
  S.sel = null;
  refreshStream();
  renderOutline();
  renderInspector();
}

// Chunked stream rendering.
const CHUNK = 120;
function refreshStream() {
  const a = byId.get(S.agent);
  const st = tj.stream;
  st.innerHTML = '';
  tj.visible = a.steps.filter(stepVisible);
  tj.rendered = 0;
  tj.lastTurn = null;
  tj.count.textContent = S.q ? `${tj.visible.length} found` : `${tj.visible.length}/${a.steps.length}`;
  st.append(h('div', { class: 'meta-line', style: { maxWidth: '980px', margin: '0 auto 10px' } },
    h('b', { text: a.id === mainAgent.id ? 'Main agent' : a.title }),
    a.agent_type && h('span', { class: 'chip', text: a.agent_type }),
    a.model && h('span', { class: 'mono', text: a.model }),
    h('span', { text: `${a.stats.modelSteps} steps · ${a.stats.calls} calls · ${fmtTok(a.stats.out)} out` }),
    a !== mainAgent && h('button', { class: 'linkbtn', text: '↑ Show where it started', onclick: () => { const s = findSpawn(a); if (s) jumpTo(s.ref); } })));
  if (!tj.visible.length) {
    st.append(h('div', { class: 'empty', text: a.steps.length ? 'No steps match these filters.' : 'This agent has no steps.' }));
  }
  tj.sentinel = h('div', { style: { height: '1px' } });
  st.append(tj.sentinel);
  renderMore(CHUNK);
  if (!tj.io) {
    tj.io = new IntersectionObserver(es => { if (es.some(e => e.isIntersecting)) renderMore(CHUNK); }, { root: st, rootMargin: '1200px' });
  }
  tj.io.disconnect();
  tj.io.observe(tj.sentinel);
  drawRibbon();
  if (S.sel && S.sel.agent === a.id) {
    const el = ensureCard(S.sel);
    if (el) { el.classList.add('sel'); el.scrollIntoView({ block: 'center' }); }
  }
}
function renderMore(n) {
  const list = tj.visible;
  const end = Math.min(list.length, tj.rendered + n);
  const frag = document.createDocumentFragment();
  for (let k = tj.rendered; k < end; k++) {
    const s = list[k];
    if (s.kind === 'prompt' || (tj.lastTurn != null && s.turn !== tj.lastTurn && s.turn > 0)) {
      if (s.turn > 0 && s.turn !== tj.lastTurn) frag.append(h('div', { class: 'turn-sep' }, h('b', { text: 'Turn ' + s.turn }), turnInfo(s)));
    }
    tj.lastTurn = s.turn;
    frag.append(card(s));
  }
  tj.rendered = end;
  tj.sentinel.before(frag);
}
function turnInfo(s) {
  const a = byId.get(s.agent);
  const t = (a.turns || []).find(x => x.turn === s.turn);
  return t ? h('span', { text: fmtMs(t.ms) }) : null;
}
function ensureCard(s) {
  const k = tj.visible.indexOf(s);
  if (k < 0) return null;
  if (k >= tj.rendered) renderMore(k - tj.rendered + 20);
  return document.getElementById('s-' + s.ref);
}
function drawRibbon() {
  const c = tj.ribbon, list = tj.visible || [];
  const w = c.clientWidth || 800;
  c.width = w * devicePixelRatio; c.height = 14 * devicePixelRatio;
  const g = c.getContext('2d');
  g.scale(devicePixelRatio, devicePixelRatio);
  const css = getComputedStyle(document.documentElement);
  const col = v => css.getPropertyValue(v).trim();
  if (!list.length) return;
  const bw = w / list.length;
  list.forEach((s, k) => {
    let v = '--faint';
    if (s.kind === 'prompt') v = '--prompt';
    else if (s.kind === 'system') v = '--sys';
    else if (stepHasError(s)) v = '--err';
    else if (s.parts.some(p => p.type === 'call')) v = '--tool';
    else if (s.parts.some(p => p.type === 'thinking')) v = '--think';
    g.fillStyle = col(v);
    g.fillRect(k * bw, v === '--err' || v === '--prompt' ? 0 : 3, Math.max(1, bw - (bw > 3 ? 1 : 0)), v === '--err' || v === '--prompt' ? 14 : 8);
  });
  if (S.sel) {
    const k = list.indexOf(S.sel);
    if (k >= 0) { g.fillStyle = col('--accent'); g.fillRect(k * bw - 1, 0, Math.max(2, bw), 14); }
  }
}
addEventListener('resize', () => {
  if (S.tab === 'trajectory') drawRibbon();
  if (S.tab === 'waterfall') { drawWfMinimap(); updateWfBrush(); }
});

// ---------- Cards ----------
function card(s) {
  const a = byId.get(s.agent);
  const el = h('article', { class: `card k-${s.kind}` + (stepHasError(s) ? ' has-err' : ''), id: 's-' + s.ref, tabindex: -1 });
  const prev = a.steps[s.i - 1];
  const gap = prev && s.ts && (prev.end_ts ?? prev.ts) ? s.ts - (prev.end_ts ?? prev.ts) : null;
  const hd = h('div', { class: 'hd', onclick: () => select(s) });
  if (s.kind === 'prompt') hd.append(h('span', { class: 'who', text: 'User' }), h('span', { text: 'turn ' + s.turn }));
  else if (s.kind === 'system') hd.append(h('span', { class: 'who', text: (s.label || 'system') }));
  else {
    hd.append(h('span', { class: 'who', text: 'Step ' + s.i }));
    if (s.model && s.model !== a.model) hd.append(h('span', { class: 'mono', text: s.model }));
    if (s.stop && s.stop !== 'tool_use' && s.stop !== 'end_turn') hd.append(h('span', { class: 'chip err', text: s.stop }));
  }
  hd.append(h('span', { class: 'sp' }));
  if (s.usage) hd.append(h('span', { title: `context ${ctx(s.usage)} · output ${s.usage.output}`, text: `${fmtTok(ctx(s.usage))} ctx · ${fmtTok(s.usage.output)} out` }));
  if (gap != null && gap > 0) hd.append(h('span', { title: 'Time since previous step', text: '+' + fmtMs(gap) }));
  if (s.ts) hd.append(h('span', { class: 'mono', text: fmtTime(s.ts) }));
  hd.append(h('button', { class: 'linkbtn', title: 'Copy step as Markdown', text: 'copy', onclick: e => { e.stopPropagation(); copy(stepMarkdown(s), 'Step copied'); } }));
  const bd = h('div', { class: 'bd' });
  s.parts.forEach((p, k) => { if (partVisible(p, s)) bd.append(partEl(p, s, k)); });
  el.append(hd, bd);
  el.addEventListener('click', e => { if (!e.target.closest('button, a, summary, details.tool, img, input, select')) select(s); });
  if (S.q) requestAnimationFrame(() => markText(el, S.q));
  return el;
}
function partEl(p, s, k) {
  if (p.type === 'text') return h('div', { class: 'part' }, mdEl(p.text));
  if (p.type === 'thinking') {
    if (p.hidden) return h('div', { class: 'part hiddenthink', text: 'Thinking hidden by the client' + (p.ms ? ` · ${fmtMs(p.ms)}` : '') });
    const d = h('details', { class: 'part think', open: S.thinkOpen || !!S.q },
      h('summary', {}, `Thinking${p.ms ? ' · ' + fmtMs(p.ms) : ''} · ${firstLine(p.text, 110)}`));
    let filled = false;
    const fill = () => { if (!filled) { filled = true; d.append(mdEl(p.text)); if (S.q) markText(d, S.q); } };
    if (d.open) fill(); else d.addEventListener('toggle', fill);
    return d;
  }
  if (p.type === 'call') return toolEl(p, s, k);
  return h('pre', { class: 'out', text: JSON.stringify(p, null, 2) });
}

function toolEl(c, s, k) {
  const kind = toolKind(c.name);
  const r = c.result;
  const status = !r ? h('span', { class: 'st faint', title: 'No result recorded', text: '…' })
    : r.error ? h('span', { class: 'st err-fg', text: '✗ failed' })
      : r.interrupted ? h('span', { class: 'st err-fg', text: 'interrupted' }) : h('span', { class: 'st ok-fg', text: '✓' });
  const d = h('details', { class: 'part tool k-' + kind + (r?.error ? ' err' : ''), open: !S.collapsed },
    h('summary', {},
      h('span', { class: 'faint', text: ICON[kind] }),
      h('span', { class: 'tname', text: shortName(c.name) }),
      c.summary ? h('span', { class: 'tsum', text: c.summary }) : null,
      h('span', { class: 'ttgt', title: c.target, text: c.summary && kind !== 'shell' ? '' : c.target }),
      r?.ms != null ? h('span', { class: 'tdur', text: fmtMs(r.ms) }) : null,
      status,
      h('button', { class: 'linkbtn', title: 'Why did the agent make this call?', text: 'why?', onclick: e => { e.preventDefault(); e.stopPropagation(); toggleWhy(d, s, k); } })));
  const body = h('div', { class: 'tb' });
  d.append(body);
  let filled = false;
  const fill = () => { if (filled) return; filled = true; fillTool(body, c, kind, s); if (S.q) markText(body, S.q); };
  if (d.open) fill(); else d.addEventListener('toggle', fill);
  return d;
}
function toggleWhy(d, s, k) {
  const body = d.querySelector('.tb');
  const old = body.querySelector('.why');
  if (old) { old.remove(); return; }
  if (!d.open) d.open = true;
  const bits = [];
  for (let j = k - 1; j >= 0; j--) { const p = s.parts[j]; if (p.type === 'call') break; if (p.type === 'thinking' || p.type === 'text') bits.unshift(p); }
  if (!bits.length) {
    const a = byId.get(s.agent);
    for (let i = s.i - 1; i >= 0 && !bits.length; i--) {
      const ps = a.steps[i];
      if (ps.kind === 'prompt') { bits.push({ type: 'text', text: '(Prompt) ' + ps.parts[0]?.text }); break; }
      for (let j = ps.parts.length - 1; j >= 0; j--) { const p = ps.parts[j]; if (p.type === 'call') { if (bits.length) break; continue; } if (p.type === 'thinking' || p.type === 'text') bits.unshift(p); }
    }
  }
  const why = h('div', { class: 'why' }, h('div', { class: 'lbl', text: 'Reasoning before this call' }));
  if (!bits.length) why.append(h('div', { class: 'muted', text: 'The agent wrote no reasoning before this call.' }));
  for (const b of bits) {
    if (b.type === 'thinking' && b.hidden) why.append(h('div', { class: 'muted', text: 'Thinking hidden by the client.' }));
    else why.append(h('div', {}, b.type === 'thinking' ? h('span', { class: 'faint', text: 'thinking: ' }) : null, mdEl(b.text)));
  }
  body.prepend(why);
}
function clipPre(text, cls, lines = 14) {
  const pre = h('pre', { class: cls, text });
  const n = (text.match(/\n/g) || []).length + 1;
  if (n <= lines + 4) return pre;
  const cutH = (lines * 1.5 + 1) + 'em';
  pre.classList.add('cut');
  pre.style.maxHeight = cutH;
  const btn = h('button', { class: 'linkbtn more', text: `Show all ${n} lines`, onclick: () => { const cut = pre.classList.toggle('cut'); pre.style.maxHeight = cut ? cutH : ''; btn.textContent = cut ? `Show all ${n} lines` : 'Show less'; } });
  return h('div', {}, pre, btn);
}
function sub(label, ...extra) { return h('div', { class: 'sub' }, label, ...extra); }
function fillTool(body, c, kind, s) {
  const i = c.input ?? {};
  const r = c.result;
  const str = v => typeof v === 'string' ? v : Array.isArray(v) ? v.join(' ') : '';
  if (kind === 'shell') {
    const cmd = str(i.command) || str(i.cmd) || (typeof i === 'string' ? i : '');
    body.append(h('pre', { class: 'code', text: '$ ' + (cmd || JSON.stringify(i)) }));
    const cwd = i.workdir || i.cwd;
    if (cwd) body.append(h('div', { class: 'fpath', text: 'in ' + cwd }));
  } else if (kind === 'edit') {
    const path = i.file_path || i.path || i.notebook_path;
    if (path) body.append(h('div', { class: 'fpath', text: path }));
    if (r?.patch?.length) body.append(diffHunks(r.patch));
    else if (typeof i.old_string === 'string' || typeof i.new_string === 'string') body.append(diffPair(i.old_string || '', i.new_string || ''));
    else if (Array.isArray(i.edits)) i.edits.forEach(e => body.append(diffPair(e.old_string || '', e.new_string || '')));
    else if (typeof i.content === 'string') body.append(diffPair('', i.content, true));
    else if (typeof (i.input ?? i.patch ?? i) === 'string') body.append(patchText(i.input ?? i.patch ?? i));
    else body.append(inputView(i));
  } else if (kind === 'todo') {
    const items = i.todos || i.plan || [];
    body.append(h('ul', { class: 'todos' }, items.map(t => {
      const st = t.status || '';
      return h('li', { class: st === 'completed' ? 'done' : st === 'in_progress' ? 'doing' : '' },
        h('span', { text: st === 'completed' ? '☑' : st === 'in_progress' ? '◐' : '☐' }), t.content || t.step || JSON.stringify(t));
    })));
    if (i.explanation) body.append(mdEl(i.explanation));
  } else if (kind === 'agent') {
    const child = c.child && byId.get(c.child);
    body.append(h('div', { class: 'meta-line' },
      (i.subagent_type || i.agent_type) && h('span', { class: 'chip', text: i.subagent_type || i.agent_type }),
      i.model && h('span', { class: 'mono', text: i.model }),
      i.run_in_background && h('span', { class: 'chip', text: 'background' })));
    const prompt = i.prompt || i.message || i.task;
    if (prompt) {
      const pd = h('details', {}, h('summary', { class: 'sub', style: { cursor: 'pointer' } }, 'Prompt sent to the agent'));
      pd.addEventListener('toggle', () => { if (pd.children.length === 1) pd.append(mdEl(prompt)); }, { once: true });
      body.append(pd);
    }
    if (child) {
      const box = h('div', { class: 'nested', hidden: true });
      const btn = h('button', { class: 'iconbtn', text: `Show subagent thread · ${child.stats.modelSteps} steps · ${child.stats.calls} calls` });
      btn.addEventListener('click', () => {
        box.hidden = !box.hidden;
        if (!box.hidden && !box.childElementCount) renderNested(box, child);
        btn.classList.toggle('on', !box.hidden);
      });
      body.append(h('div', { class: 'btnrow' }, btn,
        h('button', { class: 'iconbtn', text: 'Open as main view', onclick: () => selectAgent(child.id) })), box);
    }
  } else if (kind === 'read' || kind === 'search' || kind === 'web') {
    body.append(inputView(i));
  } else {
    body.append(inputView(i));
  }
  if (!r) { body.append(h('div', { class: 'note', text: 'No result recorded. The call may have been cut off.' })); return; }
  if (!S.show.result) return;
  const label = kind === 'agent' ? 'Report' : r.error ? 'Error' : 'Result';
  const head = sub(label, r.ts ? h('span', { class: 'faint', text: fmtTime(r.ts) }) : null);
  if (kind === 'edit' && !r.error && (r.patch?.length || i.old_string != null || typeof i.content === 'string')) {
    body.append(h('div', { class: 'note', text: firstLine(r.text, 200) }));
  } else if (r.text || !r.images?.length) {
    body.append(head);
    if (kind === 'agent' || kind === 'web') body.append(clipMd(r.text));
    else body.append(clipPre(r.text || '(empty)', 'out' + (r.error ? ' err' : ''), kind === 'read' ? 4 : kind === 'search' ? 8 : 14));
  }
  if (r.stderr) body.append(sub('stderr'), clipPre(r.stderr, 'out err'));
  if (r.images?.length) body.append(h('div', { class: 'imgs' }, r.images.map(src => h('img', { src, alt: 'Tool image', onclick: () => lightbox(src) }))));
  if (r.truncated) body.append(h('div', { class: 'note', text: `Cut at 256 KB. Full text is in the log, line ${s.line}.` }));
}
function clipMd(text) {
  const box = h('div', { class: 'md clip', style: { '--fade': 'var(--panel)' }, html: md(text) });
  const wrap = h('div', {}, box);
  requestAnimationFrame(() => {
    if (box.scrollHeight > box.clientHeight + 4) wrap.append(h('button', { class: 'linkbtn', text: 'Show all', onclick: e => { box.classList.add('open'); e.target.remove(); } }));
    else box.classList.add('open');
  });
  return wrap;
}
function inputView(i) {
  if (typeof i === 'string') return clipPre(i, 'code');
  if (i == null || typeof i !== 'object') return h('pre', { class: 'code', text: String(i) });
  const entries = Object.entries(i).filter(([k]) => k !== 'description');
  const simple = entries.every(([, v]) => v == null || typeof v !== 'object');
  const long = entries.some(([, v]) => typeof v === 'string' && (v.length > 160 || v.includes('\n')));
  if (simple && !long && entries.length) {
    return h('dl', { class: 'kv' }, entries.map(([k, v]) => [h('dt', { text: k }), h('dd', { text: String(v) })]));
  }
  if (simple && entries.length) {
    const box = h('div', {});
    for (const [k, v] of entries) {
      if (typeof v === 'string' && (v.length > 160 || v.includes('\n'))) box.append(sub(k), clipPre(v, 'code', 10));
      else box.append(h('dl', { class: 'kv' }, h('dt', { text: k }), h('dd', { text: String(v) })));
    }
    return box;
  }
  return clipPre(JSON.stringify(i, null, 2), 'code');
}
function diffHunks(hunks) {
  const pre = h('pre', { class: 'diff' });
  for (const hk of hunks) {
    let o = hk.oldStart, n = hk.newStart;
    pre.append(h('span', { class: 'h', text: `@@ -${hk.oldStart},${hk.oldLines} +${hk.newStart},${hk.newLines} @@` }));
    for (const line of hk.lines || []) {
      const c = line[0];
      const cls = c === '+' ? 'a' : c === '-' ? 'd' : '';
      const num = c === '+' ? n++ : c === '-' ? o++ : (o++, n++);
      pre.append(h('span', { class: cls }, h('span', { class: 'ln', text: num }), line));
    }
  }
  return wrapDiff(pre);
}
function diffPair(a, b, onlyAdd) {
  const pre = h('pre', { class: 'diff' });
  if (!onlyAdd) for (const l of a.split('\n')) pre.append(h('span', { class: 'd', text: '-' + l }));
  for (const l of b.split('\n')) pre.append(h('span', { class: 'a', text: '+' + l }));
  return wrapDiff(pre);
}
function patchText(text) {
  const pre = h('pre', { class: 'diff' });
  for (const l of String(text).split('\n')) {
    const cls = l.startsWith('***') || l.startsWith('@@') ? 'h' : l.startsWith('+') ? 'a' : l.startsWith('-') ? 'd' : '';
    pre.append(h('span', { class: cls, text: l }));
  }
  return wrapDiff(pre);
}
function wrapDiff(pre) {
  const n = pre.childElementCount;
  if (n <= 40) return pre;
  pre.classList.add('cut');
  pre.style.maxHeight = '28em';
  const btn = h('button', { class: 'linkbtn more', text: `Show all ${n} lines`, onclick: () => { const cut = pre.classList.toggle('cut'); pre.style.maxHeight = cut ? '28em' : ''; btn.textContent = cut ? `Show all ${n} lines` : 'Show less'; } });
  return h('div', {}, pre, btn);
}
function renderNested(box, child) {
  const list = child.steps.filter(stepVisible);
  let shown = 0;
  const more = h('button', { class: 'iconbtn' });
  const add = () => {
    const end = Math.min(list.length, shown + 60);
    for (let k = shown; k < end; k++) more.before(card(list[k]));
    shown = end;
    more.hidden = shown >= list.length;
    more.textContent = `Show ${Math.min(60, list.length - shown)} more steps`;
  };
  box.append(more);
  if (!list.length) box.prepend(h('div', { class: 'muted', text: 'No steps match these filters.' }));
  add();
  more.addEventListener('click', add);
}
function lightbox(src) {
  const o = h('div', { class: 'overlay', onclick: () => o.remove() }, h('img', { src, alt: 'Tool image' }));
  document.body.append(o);
}
function markText(root, q) {
  if (!q) return;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, { acceptNode: n => n.parentElement.closest('mark, button, summary') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT });
  const nodes = [];
  while (walker.nextNode()) if (walker.currentNode.nodeValue.toLowerCase().includes(q)) nodes.push(walker.currentNode);
  for (const node of nodes.slice(0, 200)) {
    const text = node.nodeValue, low = text.toLowerCase();
    const frag = document.createDocumentFragment();
    let at = 0, k;
    while ((k = low.indexOf(q, at)) >= 0) {
      frag.append(text.slice(at, k), h('mark', { text: text.slice(k, k + q.length) }));
      at = k + q.length;
    }
    frag.append(text.slice(at));
    node.replaceWith(frag);
  }
}

// ---------- Selection and inspector ----------
function select(s, scroll) {
  if (S.agent !== s.agent) selectAgent(s.agent);
  document.querySelectorAll('.card.sel').forEach(e => e.classList.remove('sel'));
  S.sel = s;
  const el = ensureCard(s) || document.getElementById('s-' + s.ref);
  if (el) {
    el.classList.add('sel');
    if (scroll) { el.scrollIntoView({ block: 'start' }); el.classList.remove('flash'); void el.offsetWidth; el.classList.add('flash'); }
  }
  try { history.replaceState(null, '', '#' + encodeURIComponent(s.ref)); } catch { /* file URL */ }
  renderInspector();
  drawRibbon();
  renderOutline();
}
function jumpTo(ref) {
  const [aid, idx] = String(ref).split('#');
  const a = byId.get(aid) || (aid === 'main' ? mainAgent : null);
  const s = a?.steps[+idx];
  if (!s) { toast('Step not found: ' + ref); return; }
  setTab('trajectory');
  if (S.agent !== a.id) { S.agent = a.id; S.sel = s; refreshStream(); renderOutline(); }
  if (!stepVisible(s)) {
    S.show = { ...ALL_SHOW }; S.tools = new Set(); S.errorsOnly = false; S.q = '';
    if (tj.search) tj.search.value = '';
    refreshAll();
  }
  requestAnimationFrame(() => select(s, true));
}
function searchFor(text) {
  setTab('trajectory');
  S.q = text.toLowerCase();
  if (tj.search) tj.search.value = text;
  S.show = { ...ALL_SHOW };
  refreshAll();
}
function moveSel(dir) {
  const list = tj.visible || [];
  if (!list.length) return;
  let k = S.sel ? list.indexOf(S.sel) : -1;
  k = k < 0 ? (dir > 0 ? 0 : list.length - 1) : Math.max(0, Math.min(list.length - 1, k + dir));
  select(list[k], true);
}
function nextWhere(pred, dir) {
  const a = byId.get(S.agent);
  const from = S.sel && S.sel.agent === a.id ? S.sel.i : (dir > 0 ? -1 : a.steps.length);
  for (let i = from + dir; i >= 0 && i < a.steps.length; i += dir) {
    if (pred(a.steps[i])) { jumpTo(a.steps[i].ref); return true; }
  }
  toast(dir > 0 ? 'No more below' : 'No more above');
  return false;
}
function renderInspector() {
  const p = tj.insp;
  if (!p) return;
  p.innerHTML = '';
  const s = S.sel;
  if (!s) {
    p.append(h('div', { class: 'big', text: 'Inspector' }),
      h('p', { class: 'muted', text: 'Select a step to see its timing, tokens, and raw data.' }),
      h('h3', { text: 'Keys' }), keysList());
    return;
  }
  const a = byId.get(s.agent);
  p.append(h('div', { class: 'big', text: s.kind === 'prompt' ? `Prompt · turn ${s.turn}` : s.kind === 'system' ? (s.label || 'System') : `Step ${s.i}` }),
    h('div', { class: 'muted mono', text: s.ref }));
  const end = Math.max(s.end_ts ?? s.ts ?? 0, ...s.parts.filter(x => x.type === 'call' && x.result?.ts).map(x => x.result.ts));
  const facts = [
    ['Agent', a.id === mainAgent.id ? 'Main agent' : a.title],
    ['Turn', s.turn],
    ['Started', s.ts ? fmtDate(s.ts) + ' · ' + fmtTime(s.ts) : null],
    ['Took', s.ts && end > s.ts ? fmtMs(end - s.ts) + ' (with tools)' : null],
    ['Model', s.model],
    ['Stop', s.stop],
    ['Log line', s.line],
  ].filter(([, v]) => v != null && v !== '');
  p.append(h('dl', { class: 'kv' }, facts.map(([k, v]) => [h('dt', { text: k }), h('dd', { text: String(v) })])));
  if (s.usage) {
    const u = s.usage, total = Math.max(1, ctx(u));
    p.append(h('h3', { text: 'Tokens' }),
      h('div', { class: 'usage-bar', title: 'cache read · cache write · new input' },
        h('i', { style: { width: (u.cache_read / total * 100) + '%', background: 'var(--accent)' } }),
        h('i', { style: { width: (u.cache_write / total * 100) + '%', background: 'var(--think)' } }),
        h('i', { style: { width: (u.input / total * 100) + '%', background: 'var(--tool)' } })),
      h('dl', { class: 'kv' },
        [['Context', ctx(u)], ['Cache read', u.cache_read], ['Cache write', u.cache_write], ['New input', u.input], ['Output', u.output], ['Thinking', u.thinking]]
          .map(([k, v]) => [h('dt', { text: k }), h('dd', { text: v.toLocaleString() })])));
  }
  const calls = s.parts.filter(x => x.type === 'call');
  if (calls.length) {
    p.append(h('h3', { text: 'Calls' }), h('ul', { class: 'calls-mini' }, calls.map(c => h('li', {
      onclick: () => { const el = document.getElementById('s-' + s.ref); el?.querySelectorAll('details.tool').forEach(d => { if (d.querySelector('.tname')?.textContent === shortName(c.name)) d.open = true; }); },
    }, h('span', { class: c.result?.error ? 'err-fg' : 'ok-fg', text: c.result ? (c.result.error ? '✗' : '✓') : '…' }),
      h('b', { text: shortName(c.name) }), h('span', { class: 'ellipsis muted', text: c.summary || c.target }),
      h('span', { class: 'faint nowrap', text: fmtMs(c.result?.ms) })))));
  }
  p.append(h('h3', { text: 'Actions' }), h('div', { class: 'btnrow' },
    h('button', { class: 'iconbtn', text: 'Copy Markdown', onclick: () => copy(stepMarkdown(s), 'Step copied') }),
    h('button', { class: 'iconbtn', text: 'Copy JSON', onclick: () => copy(JSON.stringify(cleanStep(s), null, 2), 'JSON copied') }),
    h('button', { class: 'iconbtn', text: 'Copy ref', onclick: () => copy(s.ref, 'Reference copied') })));
  p.append(h('h3', { text: 'Raw step' }));
  const tree = h('div', { class: 'tree' });
  tree.append(node(null, cleanStep(s), true));
  p.append(tree);
}
function cleanStep(s) {
  const { _text, i, agent, ref, ...rest } = s;
  return rest;
}
function node(key, v, open) {
  const k = key == null ? '' : `<span class="k">${esc(key)}</span>: `;
  if (v && typeof v === 'object') {
    const d = h('details', { open });
    d.append(h('summary', { html: `${k}<span class="faint">${Array.isArray(v) ? '[' + v.length + ']' : '{' + Object.keys(v).length + '}'}</span>` }));
    const fill = () => { if (d.childElementCount === 1) for (const [kk, x] of Object.entries(v)) d.append(node(kk, x, false)); };
    if (open) fill(); else d.addEventListener('toggle', fill);
    return d;
  }
  const text = typeof v === 'string' && v.length > 2000 ? JSON.stringify(v.slice(0, 2000)) + ' …' : JSON.stringify(v);
  return h('div', { html: `${k}<span class="${typeof v === 'string' ? 's' : 'n'}">${esc(text)}</span>` });
}

// ---------- Markdown export ----------
function stepMarkdown(s) {
  const out = [];
  const a = byId.get(s.agent);
  if (s.kind === 'prompt') { out.push(`### Prompt (turn ${s.turn})`, '', s.parts[0]?.text || ''); return out.join('\n'); }
  if (s.kind === 'system') return `> **${s.label || 'system'}**: ${s.parts[0]?.text || ''}`;
  out.push(`### ${a.id === mainAgent.id ? '' : a.title + ' · '}Step ${s.i}${s.ts ? ' · ' + fmtTime(s.ts) : ''}`);
  for (const p of s.parts) {
    if (!partVisible(p, s)) continue;
    if (p.type === 'text') out.push('', p.text);
    if (p.type === 'thinking') out.push('', p.hidden ? '> _(thinking hidden)_' : p.text.split('\n').map(l => '> ' + l).join('\n'));
    if (p.type === 'call') {
      const fence = '````';
      out.push('', `**${shortName(p.name)}**${p.summary ? ' — ' + p.summary : ''}${p.result?.error ? ' (failed)' : ''}`);
      out.push(fence, typeof p.input === 'string' ? p.input : (p.input?.command || JSON.stringify(p.input, null, 2)), fence);
      if (p.result && S.show.result) out.push(fence, p.result.text.slice(0, 4000), fence);
    }
  }
  return out.join('\n');
}
function viewMarkdown() {
  const a = byId.get(S.agent);
  const head = `# ${D.title || shortTitle()}\n\n${D.client} · ${a.id === mainAgent.id ? 'Main agent' : a.title}\n`;
  return head + '\n' + (tj.visible || []).map(stepMarkdown).join('\n\n');
}

// ---------- Waterfall trace view ----------
const wf = {
  root: null,
  all: [],
  byId: new Map(),
  visible: [],
  collapsed: new Set(),
  sel: null,
  kind: 'all', // all | model | tool | thinking | agent | error
  q: '',
  criticalOnly: false,
  squeezeGaps: true,
  viewStart: 0,
  viewEnd: 1,
  scale: null,
  el: {},
};

function buildWaterfallTree() {
  let seq = 0;
  const uid = p => p + '-' + (++seq);
  const attached = new Set();
  const spawnMap = new Map();
  for (const a of agents) {
    if (a !== mainAgent && a.spawn_call) spawnMap.set(a.spawn_call, a);
  }

  // Fallback synthetic clock for steps missing timestamps.
  let synth = totals.start ?? 0;
  const fallbackTs = () => (synth += 100);

  function makeSpan(props) {
    return {
      id: props.id || uid(props.kind),
      parentId: null,
      kind: props.kind,
      toolKind: props.toolKind || null,
      name: props.name || '',
      subtitle: props.subtitle || '',
      agentId: props.agentId || mainAgent.id,
      step: props.step || null,
      call: props.call || null,
      part: props.part || null,
      agentObj: props.agentObj || null,
      start: props.start ?? null,
      end: props.end ?? null,
      ownStart: props.ownStart ?? props.start ?? null,
      ownEnd: props.ownEnd ?? props.end ?? null,
      dur: 0,
      selfMs: 0,
      error: !!props.error,
      descendantErrors: 0,
      descendantCount: 0,
      tokens: props.tokens || null,
      children: [],
      depth: 0,
      critical: false,
      _search: '',
    };
  }
  function addChild(parent, child) {
    child.parentId = parent.id;
    parent.children.push(child);
    return child;
  }

  function buildAgentSpans(agent, container) {
    attached.add(agent.id);
    const hasTurns = agent.steps.some(s => s.kind === 'prompt') && agent.steps.some(s => s.turn > 0);
    const turnSpans = new Map();
    const getTurnParent = s => {
      if (!hasTurns || !s.turn) return container;
      let ts = turnSpans.get(s.turn);
      if (!ts) {
        const pr = agent.steps.find(x => x.kind === 'prompt' && x.turn === s.turn);
        ts = makeSpan({
          id: `turn-${agent.id}-${s.turn}`,
          kind: 'turn',
          name: `Turn ${s.turn}`,
          subtitle: pr ? firstLine(pr.parts[0]?.text, 90) : '',
          agentId: agent.id,
          step: pr || s,
          start: pr?.ts ?? s.ts,
          end: pr?.ts ?? s.ts,
        });
        turnSpans.set(s.turn, ts);
        addChild(container, ts);
      }
      return ts;
    };

    let ready = null;
    for (const s of agent.steps) {
      const parent = getTurnParent(s);
      const ts = s.ts ?? fallbackTs();
      if (s.kind === 'prompt') {
        addChild(parent, makeSpan({
          id: `step-${s.ref}`,
          kind: 'prompt',
          name: `Prompt · T${s.turn}`,
          subtitle: firstLine(s.parts[0]?.text, 100),
          agentId: agent.id,
          step: s,
          start: ts,
          end: ts,
        }));
        ready = ts;
        continue;
      }
      if (s.kind === 'system') {
        addChild(parent, makeSpan({
          id: `step-${s.ref}`,
          kind: 'system',
          name: s.label || 'System',
          subtitle: firstLine(s.parts[0]?.text, 100),
          agentId: agent.id,
          step: s,
          start: ts,
          end: s.end_ts ?? ts,
        }));
        continue;
      }

      // Model step
      const rawEnd = s.end_ts ?? ts;
      const modelStart = ready != null && ts >= ready && ts - ready < 10 * 60000 ? Math.min(ready, ts) : ts;
      const modelEnd = Math.max(rawEnd, modelStart + 1);
      const textPart = s.parts.find(p => p.type === 'text');
      const callCount = s.parts.filter(p => p.type === 'call').length;
      const modelShort = (s.model || agent.model || '').replace(/^claude-/, '');
      const u = s.usage;
      const stepSpan = makeSpan({
        id: `step-${s.ref}`,
        kind: 'model',
        name: `Step ${s.i}` + (modelShort ? ` · ${modelShort}` : ''),
        subtitle: textPart ? firstLine(textPart.text, 80) : (callCount ? plural(callCount, 'tool call') : (s.stop || '')),
        agentId: agent.id,
        step: s,
        start: modelStart,
        end: modelEnd,
        ownStart: modelStart,
        ownEnd: modelEnd,
        tokens: u ? { out: u.output, input: u.input, cacheRead: u.cache_read, cacheWrite: u.cache_write, thinking: u.thinking, peakCtx: ctx(u) } : null,
      });
      addChild(parent, stepSpan);
      ready = modelEnd;

      // Thinking & Tool call child spans
      let thinkCursor = modelStart;
      s.parts.forEach((p, idx) => {
        if (p.type === 'thinking' && (p.ms > 0 || (!p.hidden && p.text && p.text.trim()))) {
          const dur = p.ms || Math.min(600, Math.max(40, modelEnd - thinkCursor));
          const t0 = thinkCursor;
          const t1 = Math.min(modelEnd, t0 + dur);
          addChild(stepSpan, makeSpan({
            id: `think-${s.ref}-${idx}`,
            kind: 'thinking',
            name: 'Thinking',
            subtitle: p.hidden ? '(hidden by client)' : firstLine(p.text, 90),
            agentId: agent.id,
            step: s,
            part: p,
            start: t0,
            end: Math.max(t1, t0 + 1),
          }));
          thinkCursor = Math.max(thinkCursor, t1);
        } else if (p.type === 'call') {
          const r = p.result;
          const tKind = toolKind(p.name);
          let cStart = modelEnd;
          let cEnd = r?.ts ?? (r?.ms != null ? modelEnd + r.ms : modelEnd + 1);
          if (r?.ts != null && r?.ms != null) {
            cStart = Math.max(modelStart, r.ts - r.ms);
            cEnd = Math.max(r.ts, cStart + 1);
          } else {
            cEnd = Math.max(cEnd, cStart + (r?.ms || 1));
          }
          const callSpan = makeSpan({
            id: `call-${s.ref}-${idx}`,
            kind: 'tool',
            toolKind: tKind,
            name: shortName(p.name),
            subtitle: p.summary || p.target || '',
            agentId: agent.id,
            step: s,
            call: p,
            start: cStart,
            end: cEnd,
            error: !!r?.error || !!r?.interrupted,
          });
          addChild(stepSpan, callSpan);
          ready = Math.max(ready, cEnd);

          // Attach spawned subagent under this tool call
          const childAgent = (p.child && byId.get(p.child)) || (p.id && spawnMap.get(p.id));
          if (childAgent && !attached.has(childAgent.id)) {
            const subSpan = makeSpan({
              id: `agent-${childAgent.id}`,
              kind: 'agent',
              name: childAgent.title || childAgent.id,
              subtitle: [childAgent.agent_type, childAgent.model].filter(Boolean).join(' · '),
              agentId: childAgent.id,
              agentObj: childAgent,
              start: childAgent.stats.start ?? cStart,
              end: childAgent.stats.end ?? cEnd,
            });
            addChild(callSpan, subSpan);
            buildAgentSpans(childAgent, subSpan);
          }
        }
      });
    }
  }

  const root = makeSpan({
    id: 'root',
    kind: 'session',
    name: D.title || shortTitle(),
    subtitle: [D.client, totals.models[0]].filter(Boolean).join(' · '),
    agentId: mainAgent.id,
    agentObj: mainAgent,
    start: totals.start ?? 0,
    end: totals.end ?? 1,
  });
  buildAgentSpans(mainAgent, root);

  // Attach any unlinked subagents
  for (const a of agents) {
    if (attached.has(a.id)) continue;
    const subSpan = makeSpan({
      id: `agent-${a.id}`,
      kind: 'agent',
      name: a.title || a.id,
      subtitle: [a.agent_type, a.model].filter(Boolean).join(' · '),
      agentId: a.id,
      agentObj: a,
      start: a.stats.start ?? root.start,
      end: a.stats.end ?? root.end,
    });
    addChild(root, subSpan);
    buildAgentSpans(a, subSpan);
  }

  // Bottom-up aggregation: bounds, selfMs, errors, descendants, tokens, search text.
  const all = [];
  const map = new Map();
  function finalize(sp, depth) {
    sp.depth = depth;
    all.push(sp);
    map.set(sp.id, sp);
    let minS = sp.start, maxE = sp.end;
    let descCnt = 0, descErr = 0;
    let aggTok = sp.tokens ? { ...sp.tokens } : null;
    const intervals = [];

    for (const c of sp.children) {
      finalize(c, depth + 1);
      if (c.start != null) minS = minS == null ? c.start : Math.min(minS, c.start);
      if (c.end != null) maxE = maxE == null ? c.end : Math.max(maxE, c.end);
      descCnt += 1 + c.descendantCount;
      descErr += (c.error ? 1 : 0) + c.descendantErrors;
      if (c.start != null && c.end != null && c.end > c.start) intervals.push([c.start, c.end]);
      if (c.tokens && sp.kind !== 'model') {
        if (!aggTok) aggTok = { out: 0, input: 0, cacheRead: 0, cacheWrite: 0, thinking: 0, peakCtx: 0 };
        aggTok.out += c.tokens.out || 0;
        aggTok.input += c.tokens.input || 0;
        aggTok.cacheRead += c.tokens.cacheRead || 0;
        aggTok.cacheWrite += c.tokens.cacheWrite || 0;
        aggTok.thinking += c.tokens.thinking || 0;
        aggTok.peakCtx = Math.max(aggTok.peakCtx, c.tokens.peakCtx || 0);
      }
    }

    sp.start = minS ?? 0;
    sp.end = Math.max(maxE ?? sp.start, sp.start);
    sp.dur = sp.end - sp.start;
    sp.descendantCount = descCnt;
    sp.descendantErrors = descErr;
    if (aggTok) sp.tokens = aggTok;

    // Self time = span duration minus merged union of direct children intervals.
    if (intervals.length && sp.dur > 0) {
      intervals.sort((a, b) => a[0] - b[0]);
      let covered = 0, curS = intervals[0][0], curE = intervals[0][1];
      for (let i = 1; i < intervals.length; i++) {
        const [a, b] = intervals[i];
        if (a <= curE) curE = Math.max(curE, b);
        else { covered += curE - curS; curS = a; curE = b; }
      }
      covered += curE - curS;
      sp.selfMs = Math.max(0, sp.dur - covered);
    } else {
      sp.selfMs = sp.dur;
    }

    sp._search = [sp.name, sp.subtitle, sp.kind, sp.call?.target, sp.call?.result?.stderr, sp.step?.model].filter(Boolean).join(' ').toLowerCase();
  }
  finalize(root, 0);

  // Critical path: trace blocking chain from root to deepest active bottleneck.
  function markCritical(sp) {
    sp.critical = true;
    if (!sp.children.length) return;
    const kids = sp.children.filter(c => c.dur > 0);
    if (!kids.length) return;
    // Pick child finishing closest to parent's end, then walk backwards through blocking predecessors.
    const sorted = [...kids].sort((a, b) => b.end - a.end);
    let cur = sorted[0];
    const chain = [cur];
    for (let guard = 0; guard < kids.length; guard++) {
      let best = null;
      for (const c of kids) {
        if (c === cur || c.end > cur.start + 50) continue;
        if (!best || c.end > best.end) best = c;
      }
      if (!best) break;
      chain.push(best);
      cur = best;
    }
    for (const c of chain) markCritical(c);
  }
  markCritical(root);

  return { root, all, map };
}

function buildWfScale() {
  const root = wf.root;
  if (!root) return { toV: () => 0, fromV: () => 0, totalV: 1, gaps: [], start: 0, end: 1 };
  const start = root.start, end = Math.max(root.end, start + 1);
  if (!wf.squeezeGaps) {
    const total = end - start;
    return {
      start, end, totalV: total, gaps: [],
      toV: t => Math.max(0, Math.min(total, t - start)),
      fromV: v => start + v,
    };
  }
  const GAP_THRESHOLD = 15000;
  const segs = [];
  for (const sp of wf.all) {
    if (sp.kind === 'model' || sp.kind === 'tool' || sp.kind === 'thinking') {
      segs.push([sp.start, Math.max(sp.end, sp.start + 1)]);
    } else if (sp.kind === 'prompt' || sp.kind === 'system') {
      segs.push([sp.start, sp.start + 1]);
    }
  }
  if (!segs.length) segs.push([start, end]);
  segs.sort((a, b) => a[0] - b[0]);
  const merged = [];
  for (const [a, b] of segs) {
    const last = merged[merged.length - 1];
    if (last && a <= last[1] + GAP_THRESHOLD) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  const activeTotal = merged.reduce((sum, [a, b]) => sum + (b - a), 0) || 1;
  const gapSlot = Math.max(activeTotal * 0.028, 1200);
  let v = 0;
  const blocks = [];
  const gaps = [];
  for (let k = 0; k < merged.length; k++) {
    const [a, b] = merged[k];
    blocks.push({ a, b, v });
    v += b - a;
    if (k < merged.length - 1) {
      const nextA = merged[k + 1][0];
      gaps.push({ v0: v, v1: v + gapSlot, a: b, b: nextA, realMs: nextA - b });
      v += gapSlot;
    }
  }
  const totalV = v || 1;
  const toV = t => {
    if (t <= blocks[0].a) return 0;
    let lo = 0, hi = blocks.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (blocks[mid].a <= t) lo = mid; else hi = mid - 1; }
    const m = blocks[lo];
    if (t <= m.b) return m.v + (t - m.a);
    const g = gaps[lo];
    if (!g) return totalV;
    const frac = Math.min(1, (t - g.a) / Math.max(1, g.b - g.a));
    return g.v0 + frac * (g.v1 - g.v0);
  };
  const fromV = vx => {
    if (vx <= 0) return blocks[0].a;
    if (vx >= totalV) return blocks[blocks.length - 1].b;
    for (let k = 0; k < blocks.length; k++) {
      const m = blocks[k];
      const mEnd = m.v + (m.b - m.a);
      if (vx <= mEnd) return m.a + (vx - m.v);
      const g = gaps[k];
      if (g && vx <= g.v1) return g.a + ((vx - g.v0) / Math.max(1, g.v1 - g.v0)) * (g.b - g.a);
    }
    return end;
  };
  return { start, end, totalV, gaps, toV, fromV };
}

function renderWaterfall() {
  const v = views.waterfall;
  v.innerHTML = '';
  const built = buildWaterfallTree();
  wf.root = built.root;
  wf.all = built.all;
  wf.byId = built.map;
  wf.sel = wf.root;
  // Auto-collapse thinking spans if trace is large so it stays scannable on first load.
  wf.collapsed.clear();
  if (wf.all.length > 350) {
    for (const sp of wf.all) {
      if (sp.kind === 'agent' || (sp.kind === 'model' && sp.children.length > 4)) wf.collapsed.add(sp.id);
    }
  }
  wf.scale = buildWfScale();

  const wrap = h('div', { class: 'wf-wrap' + (S.wfInsp ? '' : ' no-insp') });
  wrap.style.setProperty('--wf-insp', S.wfInspW + 'px');
  const main = h('section', { class: 'wf-main' });
  const toolbar = h('div', { class: 'wf-toolbar' });
  const summary = h('div', { class: 'wf-summary' });

  // Minimap + brush
  const minimap = h('div', { class: 'wf-minimap', title: 'Drag handles to zoom, drag window to pan, double-click to reset' });
  const miniCanvas = h('canvas', {});
  const shadeL = h('div', { class: 'wf-brush-shade', style: { left: 0, width: '0%' } });
  const shadeR = h('div', { class: 'wf-brush-shade', style: { right: 0, width: '0%' } });
  const brushWin = h('div', { class: 'wf-brush-win', style: { left: '0%', width: '100%' } },
    h('div', { class: 'wf-brush-hdl l', 'data-hdl': 'l' }),
    h('div', { class: 'wf-brush-hdl r', 'data-hdl': 'r' }));
  minimap.append(miniCanvas, shadeL, shadeR, brushWin);

  // Stage: split header + full-height draggable splitter + scrollable rows
  const stage = h('div', { class: 'wf-stage' });
  stage.style.setProperty('--wf-left', S.wfLeft + 'px');
  const head = h('div', { class: 'wf-head' });
  const headL = h('div', { class: 'wf-head-l' }, h('span', { text: 'Span hierarchy' }), h('span', { class: 'faint', id: 'wf-vis-cnt' }));
  const headR = h('div', { class: 'wf-head-r', title: 'Drag to zoom into a time range' });
  head.append(headL, headR);

  const vsplit = h('div', { class: 'wf-vsplit', title: 'Drag to adjust left/right pane split (double-click to reset)' });
  const body = h('div', { class: 'wf-body', tabindex: -1 });
  const rows = h('div', { class: 'wf-rows' });
  const crosshair = h('div', { class: 'wf-crosshair' });
  const crosshairLbl = h('div', { class: 'wf-crosshair-lbl' });
  body.append(rows);
  stage.append(head, vsplit, body, crosshair, crosshairLbl);

  const inspResizer = h('div', { class: 'resizer wf-insp-resizer', title: 'Drag to resize inspector (double-click to reset)' });
  const insp = h('aside', { class: 'wf-insp' });

  main.append(toolbar, summary, minimap, stage);
  wrap.append(main, inspResizer, insp);
  v.append(wrap);

  // Floating tooltip (singleton)
  let tip = document.querySelector('.wf-tip');
  if (!tip) { tip = h('div', { class: 'wf-tip' }); document.body.append(tip); }

  wf.el = { wrap, main, toolbar, summary, minimap, miniCanvas, shadeL, shadeR, brushWin, stage, headL, headR, vsplit, body, rows, crosshair, crosshairLbl, insp, tip };

  // Attach left/right column split resizer
  attachResizer(vsplit, {
    get: () => S.wfLeft,
    set: val => {
      const maxW = Math.max(240, (stage.clientWidth || 900) - 180);
      S.wfLeft = Math.round(Math.max(180, Math.min(maxW, val)));
      stage.style.setProperty('--wf-left', S.wfLeft + 'px');
    },
    onEnd: () => store.set('wfLeftPx', S.wfLeft),
    min: 180, max: 1400, def: 380,
  });

  // Attach inspector pane resizer
  attachResizer(inspResizer, {
    reverse: true,
    get: () => S.wfInspW,
    set: val => { S.wfInspW = Math.round(val); wrap.style.setProperty('--wf-insp', S.wfInspW + 'px'); },
    onDrag: () => { drawWfMinimap(); updateWfBrush(); },
    onEnd: val => store.set('wfInspW', Math.round(val)),
    min: 240, max: 680, def: 380,
  });

  bindWfInteractions();
  renderWfToolbar();
  renderWfSummary();
  renderWfRows();
  renderWfInspector();
  requestAnimationFrame(() => { drawWfMinimap(); updateWfBrush(); });
}

function bindWfInteractions() {
  const { minimap, brushWin, headR, stage, body, crosshair, crosshairLbl, tip } = wf.el;

  // Minimap brush interactions
  let mode = null, startX = 0, initS = 0, initE = 1;
  minimap.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    e.preventDefault();
    const rect = minimap.getBoundingClientRect();
    const frac = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
    const hdl = e.target.closest('[data-hdl]')?.dataset.hdl;
    if (hdl === 'l' || hdl === 'r') mode = hdl;
    else if (e.target.closest('.wf-brush-win')) mode = 'pan';
    else { mode = 'sweep'; wf.viewStart = frac; wf.viewEnd = Math.min(1, frac + 0.005); }
    startX = e.clientX;
    initS = wf.viewStart;
    initE = wf.viewEnd;
    minimap.setPointerCapture(e.pointerId);
  });
  minimap.addEventListener('pointermove', e => {
    if (!mode) return;
    const rect = minimap.getBoundingClientRect();
    const dx = (e.clientX - startX) / Math.max(1, rect.width);
    const minSpan = 0.001;
    if (mode === 'pan') {
      const span = initE - initS;
      let ns = Math.max(0, Math.min(1 - span, initS + dx));
      wf.viewStart = ns; wf.viewEnd = ns + span;
    } else if (mode === 'l') {
      wf.viewStart = Math.max(0, Math.min(initE - minSpan, initS + dx));
    } else if (mode === 'r') {
      wf.viewEnd = Math.min(1, Math.max(initS + minSpan, initE + dx));
    } else if (mode === 'sweep') {
      const cur = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
      wf.viewStart = Math.min(initS, cur);
      wf.viewEnd = Math.max(initS, cur, wf.viewStart + minSpan);
    }
    updateWfBrush();
    renderWfAxis();
    updateWfBars();
    updateWfZoomLabel();
  });
  const endBrush = e => {
    if (!mode) return;
    mode = null;
    try { minimap.releasePointerCapture(e.pointerId); } catch {}
  };
  minimap.addEventListener('pointerup', endBrush);
  minimap.addEventListener('pointercancel', endBrush);
  minimap.addEventListener('dblclick', resetWfZoom);

  // Drag-to-zoom on time axis header
  let dragSel = null, dragStartX = 0;
  headR.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    e.preventDefault();
    const rect = headR.getBoundingClientRect();
    dragStartX = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    dragSel = h('div', { class: 'wf-drag-sel', style: { left: dragStartX + 'px', width: '0px' } });
    headR.append(dragSel);
    headR.setPointerCapture(e.pointerId);
  });
  headR.addEventListener('pointermove', e => {
    if (!dragSel) return;
    const rect = headR.getBoundingClientRect();
    const curX = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    dragSel.style.left = Math.min(dragStartX, curX) + 'px';
    dragSel.style.width = Math.abs(curX - dragStartX) + 'px';
  });
  const endHeadDrag = e => {
    if (!dragSel) return;
    const rect = headR.getBoundingClientRect();
    const curX = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    dragSel.remove();
    dragSel = null;
    try { headR.releasePointerCapture(e.pointerId); } catch {}
    if (Math.abs(curX - dragStartX) > 8 && rect.width > 0) {
      const f0 = Math.min(dragStartX, curX) / rect.width;
      const f1 = Math.max(dragStartX, curX) / rect.width;
      const span = wf.viewEnd - wf.viewStart;
      wf.viewEnd = wf.viewStart + f1 * span;
      wf.viewStart = wf.viewStart + f0 * span;
      updateWfBrush(); renderWfAxis(); updateWfBars(); updateWfZoomLabel();
    }
  };
  headR.addEventListener('pointerup', endHeadDrag);
  headR.addEventListener('pointercancel', endHeadDrag);
  headR.addEventListener('dblclick', resetWfZoom);

  // Ctrl/Cmd + wheel zoom on stage
  stage.addEventListener('wheel', e => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    const rect = headR.getBoundingClientRect();
    const anchor = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0.5;
    zoomWf(e.deltaY > 0 ? 1.25 : 0.8, anchor);
  }, { passive: false });

  // Crosshair & floating tooltip on timeline hover
  body.addEventListener('mousemove', e => {
    const rCell = e.target.closest('.wf-r');
    if (!rCell) {
      crosshair.style.display = 'none';
      crosshairLbl.style.display = 'none';
      tip.style.display = 'none';
      return;
    }
    const stageRect = stage.getBoundingClientRect();
    const cellRect = rCell.getBoundingClientRect();
    const xInCell = Math.max(0, Math.min(cellRect.width, e.clientX - cellRect.left));
    const xInStage = e.clientX - stageRect.left;
    const frac = cellRect.width > 0 ? xInCell / cellRect.width : 0;
    const vPos = (wf.viewStart + frac * (wf.viewEnd - wf.viewStart)) * wf.scale.totalV;
    const realT = wf.scale.fromV(vPos);
    const offset = Math.max(0, realT - wf.scale.start);

    crosshair.style.display = 'block';
    crosshair.style.left = xInStage + 'px';
    crosshairLbl.style.display = 'block';
    crosshairLbl.style.left = xInStage + 'px';
    crosshairLbl.textContent = '+' + fmtMs(offset);

    const rowEl = rCell.closest('.wf-row');
    const sp = rowEl && wf.byId.get(rowEl.dataset.id);
    if (sp) {
      const pct = wf.root.dur > 0 ? (sp.dur / wf.root.dur * 100).toFixed(1) : '0.0';
      tip.innerHTML = '';
      tip.append(
        h('div', { class: 't-hd' },
          h('span', { class: 'wf-dot k-' + (sp.error ? 'err' : sp.kind) }),
          h('span', { text: sp.name }),
          sp.error ? h('span', { class: 'wf-pill err', text: 'ERROR' }) : null),
        sp.subtitle ? h('div', { class: 't-sub', text: firstLine(sp.subtitle, 120) }) : null,
        h('div', { class: 't-kv' },
          h('span', {}, 'Dur ', h('b', { text: fmtMs(sp.dur) })),
          sp.children.length ? h('span', {}, 'Self ', h('b', { text: fmtMs(sp.selfMs) })) : null,
          h('span', {}, 'Start ', h('b', { text: '+' + fmtMs(sp.start - wf.root.start) })),
          h('span', {}, 'Share ', h('b', { text: pct + '%' })),
          sp.tokens?.out ? h('span', {}, 'Out ', h('b', { text: fmtTok(sp.tokens.out) })) : null));
      tip.style.display = 'block';
      const tw = tip.offsetWidth || 260, th = tip.offsetHeight || 80;
      const lx = e.clientX + 14 + tw > innerWidth ? e.clientX - tw - 14 : e.clientX + 14;
      const ly = e.clientY + 14 + th > innerHeight ? e.clientY - th - 14 : e.clientY + 14;
      tip.style.left = Math.max(8, lx) + 'px';
      tip.style.top = Math.max(8, ly) + 'px';
    }
  });
  body.addEventListener('mouseleave', () => {
    crosshair.style.display = 'none';
    crosshairLbl.style.display = 'none';
    tip.style.display = 'none';
  });
}

function zoomWf(factor, anchor = 0.5) {
  const curSpan = wf.viewEnd - wf.viewStart;
  const nextSpan = Math.max(0.0005, Math.min(1, curSpan * factor));
  const pivot = wf.viewStart + anchor * curSpan;
  let ns = pivot - anchor * nextSpan;
  let ne = ns + nextSpan;
  if (ns < 0) { ne -= ns; ns = 0; }
  if (ne > 1) { ns -= (ne - 1); ne = 1; }
  wf.viewStart = Math.max(0, ns);
  wf.viewEnd = Math.min(1, ne);
  updateWfBrush();
  renderWfAxis();
  updateWfBars();
  updateWfZoomLabel();
}
function resetWfZoom() {
  wf.viewStart = 0; wf.viewEnd = 1;
  updateWfBrush(); renderWfAxis(); updateWfBars(); updateWfZoomLabel();
}
function zoomToSpan(sp) {
  if (!sp || !wf.scale) return;
  const v0 = wf.scale.toV(sp.start) / wf.scale.totalV;
  const v1 = wf.scale.toV(Math.max(sp.end, sp.start + 1)) / wf.scale.totalV;
  const span = Math.max(0.002, v1 - v0);
  const pad = span * 0.1;
  wf.viewStart = Math.max(0, v0 - pad);
  wf.viewEnd = Math.min(1, v1 + pad);
  updateWfBrush(); renderWfAxis(); updateWfBars(); updateWfZoomLabel();
}
function updateWfZoomLabel() {
  if (!wf.el.zoomLbl) return;
  const z = 1 / Math.max(0.0005, wf.viewEnd - wf.viewStart);
  wf.el.zoomLbl.textContent = z < 1.05 ? '100%' : z.toFixed(z < 10 ? 1 : 0) + 'x';
}

function renderWfToolbar() {
  const tb = wf.el.toolbar;
  tb.innerHTML = '';
  const errCount = wf.all.filter(sp => sp.error).length;
  const filters = [
    ['all', 'All', 'var(--accent)'],
    ['model', 'Model', 'var(--think)'],
    ['tool', 'Tools', 'var(--tool)'],
    ['thinking', 'Thinking', 'var(--think)'],
    ['agent', 'Subagents', 'var(--accent)'],
    ['error', errCount ? `Errors (${errCount})` : 'Errors', 'var(--err)'],
  ];
  const fGrp = h('div', { class: 'grp' }, filters.map(([k, label, c]) =>
    h('button', {
      class: 'toggle' + (wf.kind === k ? ' on' : ''),
      style: { '--c': c },
      onclick: () => { wf.kind = k; renderWfToolbar(); renderWfRows(); drawWfMinimap(); },
    }, h('span', { class: 'dot' }), label)));

  const q = h('input', { type: 'search', placeholder: 'Filter spans  /', value: wf.q, 'aria-label': 'Filter spans' });
  let timer;
  q.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(() => { wf.q = q.value.trim().toLowerCase(); renderWfRows(); drawWfMinimap(); }, 140);
  });
  q.addEventListener('keydown', e => {
    if (e.key === 'Escape') { q.value = ''; wf.q = ''; renderWfRows(); drawWfMinimap(); q.blur(); }
  });
  wf.el.search = q;

  const treeGrp = h('div', { class: 'grp' },
    h('button', { class: 'iconbtn', title: 'Expand all spans', text: 'Expand all', onclick: () => { wf.collapsed.clear(); renderWfRows(); } }),
    h('button', { class: 'iconbtn', title: 'Collapse to turns', text: 'Turns only', onclick: () => {
      wf.collapsed.clear();
      for (const sp of wf.all) if (sp.children.length && sp.depth >= 1) wf.collapsed.add(sp.id);
      renderWfRows();
    } }));

  const modeGrp = h('div', { class: 'grp' },
    h('button', {
      class: 'iconbtn' + (wf.criticalOnly ? ' on' : ''),
      title: 'Highlight critical path (p)',
      text: 'Critical path',
      onclick: () => { wf.criticalOnly = !wf.criticalOnly; wf.el.rows.classList.toggle('wf-crit-mode', wf.criticalOnly); renderWfToolbar(); },
    }),
    h('button', {
      class: 'iconbtn' + (wf.squeezeGaps ? ' on' : ''),
      title: 'Compress idle gaps over 15s (g)',
      text: 'Squeeze gaps',
      onclick: () => { wf.squeezeGaps = !wf.squeezeGaps; wf.scale = buildWfScale(); renderWfToolbar(); renderWfAxis(); updateWfBars(); drawWfMinimap(); updateWfBrush(); },
    }));

  wf.el.zoomLbl = h('span', { class: 'wf-zoom-lbl', text: '100%' });
  const zoomGrp = h('div', { class: 'grp' },
    h('button', { class: 'iconbtn', title: 'Zoom out', text: '−', onclick: () => zoomWf(1.5) }),
    wf.el.zoomLbl,
    h('button', { class: 'iconbtn', title: 'Zoom in', text: '+', onclick: () => zoomWf(0.65) }),
    h('button', { class: 'iconbtn', title: 'Reset zoom (0)', text: 'Reset', onclick: resetWfZoom }),
    h('button', { class: 'iconbtn' + (S.wfInsp ? ' on' : ''), title: 'Span inspector (i)', text: 'Inspector', onclick: toggleWfInspector }));

  tb.append(fGrp, h('span', { class: 'sep' }),
    h('label', { class: 'search' }, h('span', { class: 'faint', text: '⌕' }), q),
    treeGrp, h('span', { class: 'sep' }), modeGrp, h('span', { class: 'sep' }), zoomGrp);
  updateWfZoomLabel();
}

function toggleWfInspector() {
  S.wfInsp = !S.wfInsp;
  store.set('wfInsp', S.wfInsp);
  wf.el.wrap.classList.toggle('no-insp', !S.wfInsp);
  wf.el.wrap.classList.toggle('insp-open', S.wfInsp);
  renderWfToolbar();
  requestAnimationFrame(() => { drawWfMinimap(); updateWfBrush(); });
}

function renderWfSummary() {
  const s = wf.el.summary;
  s.innerHTML = '';
  const root = wf.root;
  const modelMs = wf.all.filter(x => x.kind === 'model').reduce((acc, x) => acc + Math.max(0, (x.ownEnd ?? x.end) - (x.ownStart ?? x.start)), 0);
  const toolMs = wf.all.filter(x => x.kind === 'tool').reduce((acc, x) => acc + x.dur, 0);
  const activeSum = Math.max(1, modelMs + toolMs);
  const llmPct = Math.round(modelMs / activeSum * 100);
  const toolPct = 100 - llmPct;
  const errCnt = wf.all.filter(x => x.error).length;

  s.append(
    h('span', {}, h('b', { text: wf.all.length }), ' spans'),
    h('span', {}, 'Wall ', h('b', { text: fmtMs(root.dur) })),
    totals.active && h('span', {}, 'Active ', h('b', { text: fmtMs(totals.active) })),
    errCnt ? h('span', { class: 'err-fg' }, h('b', { text: errCnt }), ' failed') : h('span', { class: 'ok-fg', text: '0 errors' }),
    h('span', {}, 'Out ', h('b', { text: fmtTok(totals.out) })),
    D.cost_usd != null && h('span', {}, 'Cost ', h('b', { text: '$' + D.cost_usd.toFixed(2) })),
    h('span', { class: 'wf-breakdown', title: `Model ${fmtMs(modelMs)} (${llmPct}%) · Tools ${fmtMs(toolMs)} (${toolPct}%)` },
      h('span', { text: `LLM ${llmPct}%` }),
      h('span', { class: 'wf-bk-bar' },
        h('i', { style: { width: llmPct + '%', background: 'var(--think)' } }),
        h('i', { style: { width: toolPct + '%', background: 'var(--tool)' } })),
      h('span', { text: `Tools ${toolPct}%` })));
}

function spanMatchesFilter(sp) {
  if (wf.kind === 'error' && !sp.error) return false;
  if (wf.kind !== 'all' && wf.kind !== 'error' && sp.kind !== wf.kind) return false;
  if (wf.q && !sp._search.includes(wf.q)) return false;
  return true;
}

function computeVisibleSpans() {
  const filtering = wf.kind !== 'all' || !!wf.q;
  const keep = new Set();
  const matched = new Set();
  if (filtering) {
    for (const sp of wf.all) {
      if (spanMatchesFilter(sp)) {
        matched.add(sp.id);
        let cur = sp;
        while (cur) { keep.add(cur.id); cur = cur.parentId ? wf.byId.get(cur.parentId) : null; }
      }
    }
  }
  const list = [];
  function walk(sp) {
    if (filtering && !keep.has(sp.id)) return;
    list.push(sp);
    if (!filtering && wf.collapsed.has(sp.id)) return;
    for (const c of sp.children) walk(c);
  }
  if (wf.root) walk(wf.root);
  wf.visible = list;
  wf.matched = matched;
  return list;
}

function renderWfAxis() {
  const hr = wf.el.headR;
  hr.innerHTML = '';
  const sc = wf.scale;
  if (!sc) return;
  const v0 = wf.viewStart * sc.totalV;
  const v1 = wf.viewEnd * sc.totalV;
  const count = 6;
  for (let i = 0; i < count; i++) {
    const frac = i / count;
    const vPos = v0 + frac * (v1 - v0);
    const realT = sc.fromV(vPos);
    const offset = Math.max(0, realT - sc.start);
    hr.append(h('div', { class: 'wf-tick', style: { left: (frac * 100) + '%' }, text: i === 0 && wf.viewStart === 0 ? '0ms' : '+' + fmtMs(offset) }));
  }
}

function barGeom(sp) {
  const sc = wf.scale;
  const vMin = wf.viewStart * sc.totalV;
  const vSpan = Math.max(1, (wf.viewEnd - wf.viewStart) * sc.totalV);
  const x0 = (sc.toV(sp.start) - vMin) / vSpan * 100;
  const x1 = (sc.toV(Math.max(sp.end, sp.start)) - vMin) / vSpan * 100;
  return { left: x0, width: Math.max(0, x1 - x0), outOfView: x1 < -2 || x0 > 102 };
}

function renderWfRows() {
  const list = computeVisibleSpans();
  renderWfAxis();
  const cntEl = document.getElementById('wf-vis-cnt');
  if (cntEl) cntEl.textContent = list.length === wf.all.length ? `${list.length} spans` : `${list.length}/${wf.all.length}`;

  const container = wf.el.rows;
  container.innerHTML = '';
  container.classList.toggle('wf-crit-mode', wf.criticalOnly);

  if (!list.length) {
    container.append(h('div', { class: 'empty', text: 'No spans match this filter.' }));
    return;
  }

  const frag = document.createDocumentFragment();
  for (const sp of list) {
    const hasKids = sp.children.length > 0;
    const isCollapsed = wf.collapsed.has(sp.id);
    const isSel = wf.sel && wf.sel.id === sp.id;
    const isMatch = wf.q && wf.matched.has(sp.id);

    const guides = h('div', { class: 'wf-indent' });
    for (let d = 0; d < sp.depth; d++) guides.append(h('span', { class: 'wf-guide' }));

    const chev = h('button', {
      class: 'wf-chev' + (hasKids ? '' : ' leaf'),
      text: isCollapsed ? '▸' : '▾',
      title: isCollapsed ? 'Expand' : 'Collapse',
      onclick: e => {
        e.stopPropagation();
        if (wf.collapsed.has(sp.id)) wf.collapsed.delete(sp.id);
        else wf.collapsed.add(sp.id);
        renderWfRows();
      },
    });

    const left = h('div', { class: 'wf-l' },
      guides,
      chev,
      h('span', { class: 'wf-dot k-' + (sp.error ? 'err' : sp.kind) }),
      sp.kind === 'tool' ? h('span', { class: 'faint', text: ICON[sp.toolKind || 'other'] }) : null,
      h('span', { class: 'wf-name', text: sp.name }),
      sp.subtitle ? h('span', { class: 'wf-sub', text: sp.subtitle }) : null,
      sp.error ? h('span', { class: 'wf-pill err', text: '✗' })
        : sp.descendantErrors ? h('span', { class: 'wf-pill err', text: sp.descendantErrors + '✗' }) : null,
      hasKids && isCollapsed ? h('span', { class: 'wf-pill', text: '+' + sp.descendantCount }) : null);

    const right = h('div', { class: 'wf-r' });
    populateWfRightCell(right, sp);

    const row = h('div', {
      class: `wf-row k-${sp.kind}` + (sp.error ? ' is-err' : '') + (sp.critical ? ' is-crit' : '') + (isSel ? ' sel' : '') + (isMatch ? ' match' : ''),
      'data-id': sp.id,
      onclick: () => selectWfSpan(sp),
      ondblclick: () => { if (sp.step) jumpTo(sp.step.ref); },
    }, left, right);
    frag.append(row);
  }
  container.append(frag);
}

function populateWfRightCell(right, sp) {
  right.innerHTML = '';
  const sc = wf.scale;
  const vMin = wf.viewStart * sc.totalV;
  const vSpan = Math.max(1, (wf.viewEnd - wf.viewStart) * sc.totalV);

  // Subtle vertical gridlines aligned with 6 axis ticks
  for (let i = 1; i < 6; i++) {
    right.append(h('div', { class: 'wf-gridline', style: { left: (i / 6 * 100) + '%' } }));
  }
  // Squeezed gap bands
  for (const g of sc.gaps) {
    const gx0 = (g.v0 - vMin) / vSpan * 100;
    const gx1 = (g.v1 - vMin) / vSpan * 100;
    if (gx1 < 0 || gx0 > 100) continue;
    right.append(h('div', { class: 'wf-gap-band', style: { left: Math.max(0, gx0) + '%', width: Math.max(0.4, Math.min(100, gx1) - Math.max(0, gx0)) + '%' } }));
  }

  const geom = barGeom(sp);
  if (geom.outOfView) return;

  if (sp.kind === 'prompt' || sp.kind === 'system') {
    right.append(h('div', { class: 'wf-marker k-' + sp.kind, style: { left: geom.left + '%' } }));
    return;
  }

  const isContainer = sp.kind === 'session' || sp.kind === 'turn' || sp.kind === 'agent';
  const cls = 'wf-bar k-' + (sp.error ? 'err' : sp.kind) + (isContainer ? ' k-container' : '') + (sp.kind === 'model' && sp.children.length ? ' has-kids' : '');
  const bar = h('div', { class: cls, style: { left: geom.left + '%', width: geom.width + '%' } });

  // For model steps with children, render solid inner LLM generation bar inside the outer envelope
  if (sp.kind === 'model' && sp.children.length && sp.ownEnd != null && sp.ownStart != null) {
    const o0 = sc.toV(sp.ownStart), o1 = sc.toV(sp.ownEnd);
    const totalBarV = Math.max(1, sc.toV(sp.end) - sc.toV(sp.start));
    const innerPct = Math.max(2, Math.min(100, (o1 - o0) / totalBarV * 100));
    bar.append(h('div', { class: 'wf-bar-inner', style: { width: innerPct + '%' } }));
  }

  // Duration label placement: inside if wide enough, otherwise right or left
  const durTxt = fmtMs(sp.dur);
  if (durTxt && durTxt !== '–') {
    const place = !isContainer && geom.width > 11 ? 'in' : (geom.left + geom.width > 86 ? 'left' : 'right');
    bar.append(h('span', { class: 'wf-dur ' + place, text: durTxt }));
  }
  right.append(bar);
}

function updateWfBars() {
  const rowEls = wf.el.rows.querySelectorAll('.wf-row');
  for (const rowEl of rowEls) {
    const sp = wf.byId.get(rowEl.dataset.id);
    const right = rowEl.querySelector('.wf-r');
    if (sp && right) populateWfRightCell(right, sp);
  }
}

function drawWfMinimap() {
  const canvas = wf.el.miniCanvas;
  if (!canvas || !wf.scale) return;
  const w = canvas.clientWidth || 600;
  const ch = canvas.clientHeight || 42;
  canvas.width = w * devicePixelRatio;
  canvas.height = ch * devicePixelRatio;
  const g = canvas.getContext('2d');
  g.scale(devicePixelRatio, devicePixelRatio);
  g.clearRect(0, 0, w, ch);
  const css = getComputedStyle(document.documentElement);
  const col = v => css.getPropertyValue(v).trim();
  const sc = wf.scale;

  // Draw squeezed gap bands
  g.fillStyle = col('--sunk');
  for (const gap of sc.gaps) {
    const x0 = gap.v0 / sc.totalV * w;
    const x1 = gap.v1 / sc.totalV * w;
    g.fillRect(x0, 0, Math.max(1, x1 - x0), ch);
  }

  const spans = wf.all.filter(sp => sp.kind !== 'session' && sp.kind !== 'turn');
  if (!spans.length) return;
  const rowH = Math.max(1.5, Math.min(3.5, (ch - 6) / Math.min(spans.length, 32)));
  spans.forEach((sp, idx) => {
    const x0 = sc.toV(sp.start) / sc.totalV * w;
    const x1 = sc.toV(Math.max(sp.end, sp.start)) / sc.totalV * w;
    const y = 3 + ((idx % 32) / Math.min(spans.length, 32)) * (ch - 6);
    const c = sp.error ? '--err' : sp.kind === 'model' || sp.kind === 'thinking' ? '--think'
      : sp.kind === 'tool' ? '--tool' : sp.kind === 'agent' ? '--accent' : '--prompt';
    g.fillStyle = col(c);
    g.fillRect(x0, y, Math.max(1.5, x1 - x0), rowH);
  });
}

function updateWfBrush() {
  if (!wf.el.brushWin) return;
  const l = wf.viewStart * 100;
  const w = Math.max(0.2, (wf.viewEnd - wf.viewStart) * 100);
  wf.el.brushWin.style.left = l + '%';
  wf.el.brushWin.style.width = w + '%';
  wf.el.shadeL.style.width = l + '%';
  wf.el.shadeR.style.width = Math.max(0, 100 - l - w) + '%';
}

function selectWfSpan(sp, scroll) {
  wf.sel = sp;
  wf.el.rows.querySelectorAll('.wf-row.sel').forEach(e => e.classList.remove('sel'));
  const el = wf.el.rows.querySelector(`.wf-row[data-id="${CSS.escape(sp.id)}"]`);
  if (el) {
    el.classList.add('sel');
    if (scroll) el.scrollIntoView({ block: 'nearest' });
  }
  renderWfInspector();
}

function moveWfSel(dir) {
  const list = wf.visible || [];
  if (!list.length) return;
  let k = wf.sel ? list.indexOf(wf.sel) : -1;
  k = k < 0 ? (dir > 0 ? 0 : list.length - 1) : Math.max(0, Math.min(list.length - 1, k + dir));
  selectWfSpan(list[k], true);
}

function renderWfInspector() {
  const p = wf.el.insp;
  if (!p) return;
  p.innerHTML = '';
  const sp = wf.sel;
  if (!sp) {
    p.append(h('div', { class: 'big', text: 'Span Inspector' }),
      h('p', { class: 'muted', text: 'Click any span in the waterfall to inspect its timing, tokens, inputs, and outputs.' }));
    return;
  }

  const a = byId.get(sp.agentId) || mainAgent;
  const pct = wf.root.dur > 0 ? (sp.dur / wf.root.dur * 100).toFixed(1) : '0.0';
  const selfPct = sp.dur > 0 ? Math.round(sp.selfMs / sp.dur * 100) : 100;

  p.append(
    h('div', { class: 'wf-insp-head' },
      h('span', { class: 'chip ' + (sp.error ? 'err' : 'client'), text: sp.kind }),
      h('div', { class: 'wf-insp-title', text: sp.name })),
    sp.subtitle ? h('div', { class: 'muted mono', style: { fontSize: '12px', wordBreak: 'break-word', marginBottom: '6px' }, text: sp.subtitle }) : null,
    h('div', { class: 'btnrow', style: { marginBottom: '8px' } },
      sp.step ? h('button', { class: 'iconbtn on', text: 'Open in Trajectory →', onclick: () => jumpTo(sp.step.ref) }) : null,
      h('button', { class: 'iconbtn', text: 'Zoom to span', onclick: () => zoomToSpan(sp) }),
      sp.step ? h('button', { class: 'iconbtn', text: 'Copy MD', onclick: () => copy(stepMarkdown(sp.step), 'Step copied') }) : null));

  // Timing KPI grid
  p.append(h('div', { class: 'wf-stat-grid' },
    h('div', { class: 'wf-stat' }, h('div', { class: 'sv', text: fmtMs(sp.dur) }), h('div', { class: 'sl', text: 'Duration' })),
    h('div', { class: 'wf-stat' }, h('div', { class: 'sv', text: fmtMs(sp.selfMs) }), h('div', { class: 'sl', text: `Self time (${selfPct}%)` })),
    h('div', { class: 'wf-stat' }, h('div', { class: 'sv', text: '+' + fmtMs(sp.start - wf.root.start) }), h('div', { class: 'sl', text: 'Start offset' })),
    h('div', { class: 'wf-stat' }, h('div', { class: 'sv', text: pct + '%' }), h('div', { class: 'sl', text: 'Of total trace' }))));

  if (sp.children.length && sp.dur > 0) {
    p.append(h('div', { class: 'wf-tbar', title: `Self ${fmtMs(sp.selfMs)} · Children ${fmtMs(sp.dur - sp.selfMs)}` },
      h('i', { style: { width: selfPct + '%', background: 'var(--accent)' } }),
      h('i', { style: { width: (100 - selfPct) + '%', background: 'var(--tool)' } })));
  }

  const facts = [
    ['Agent', a === mainAgent ? 'Main agent' : a.title],
    ['Status', sp.error ? 'Failed' : sp.descendantErrors ? `${sp.descendantErrors} child error(s)` : 'OK'],
    ['Started', sp.start ? fmtTime(sp.start) : null],
    ['Model', sp.step?.model || sp.agentObj?.model],
    ['Stop reason', sp.step?.stop],
    ['Child spans', sp.descendantCount || null],
    ['Critical path', sp.critical ? 'Yes' : 'No'],
  ].filter(([, val]) => val != null && val !== '');
  p.append(h('dl', { class: 'kv' }, facts.map(([k, val]) => [h('dt', { text: k }), h('dd', { text: String(val) })])));

  // Token usage
  if (sp.tokens) {
    const t = sp.tokens;
    const totalCtx = Math.max(1, (t.cacheRead || 0) + (t.cacheWrite || 0) + (t.input || 0));
    p.append(h('h3', { text: 'Tokens' }),
      h('div', { class: 'usage-bar', title: 'cache read · cache write · new input' },
        h('i', { style: { width: ((t.cacheRead || 0) / totalCtx * 100) + '%', background: 'var(--accent)' } }),
        h('i', { style: { width: ((t.cacheWrite || 0) / totalCtx * 100) + '%', background: 'var(--think)' } }),
        h('i', { style: { width: ((t.input || 0) / totalCtx * 100) + '%', background: 'var(--tool)' } })),
      h('dl', { class: 'kv' }, [
        ['Peak context', t.peakCtx], ['Output', t.out], ['Cache read', t.cacheRead], ['Cache write', t.cacheWrite], ['New input', t.input], ['Thinking', t.thinking],
      ].filter(([, v]) => v).map(([k, v]) => [h('dt', { text: k }), h('dd', { text: v.toLocaleString() })])));
  }

  // Span-specific payload details
  if (sp.kind === 'tool' && sp.call) {
    p.append(h('h3', { text: 'Tool call' }));
    const tb = h('div', { style: { display: 'flex', flexDirection: 'column', gap: '8px' } });
    fillTool(tb, sp.call, sp.toolKind || toolKind(sp.call.name), sp.step);
    p.append(tb);
  } else if (sp.kind === 'thinking' && sp.part) {
    p.append(h('h3', { text: 'Thinking' }), sp.part.hidden
      ? h('div', { class: 'hiddenthink', text: 'Thinking hidden by the client.' })
      : mdEl(sp.part.text));
  } else if (sp.kind === 'prompt' && sp.step) {
    p.append(h('h3', { text: 'Prompt' }), mdEl(sp.step.parts[0]?.text || ''));
  } else if (sp.kind === 'model' && sp.step) {
    const replies = sp.step.parts.filter(x => x.type === 'text');
    if (replies.length) p.append(h('h3', { text: 'Reply' }), clipMd(replies.map(x => x.text).join('\n\n')));
    const calls = sp.children.filter(c => c.kind === 'tool');
    if (calls.length) {
      p.append(h('h3', { text: `Tool calls (${calls.length})` }),
        h('ul', { class: 'calls-mini' }, calls.map(c => h('li', { onclick: () => selectWfSpan(c, true) },
          h('span', { class: c.error ? 'err-fg' : 'ok-fg', text: c.error ? '✗' : '✓' }),
          h('b', { text: c.name }),
          h('span', { class: 'ellipsis muted', text: c.subtitle }),
          h('span', { class: 'faint nowrap', text: fmtMs(c.dur) })))));
    }
  } else if (sp.children.length) {
    // Breakdown of child tool calls inside turn/agent/session
    const byTool = new Map();
    const walkTools = x => {
      if (x.kind === 'tool') {
        const r = byTool.get(x.name) || { name: x.name, n: 0, err: 0, ms: 0 };
        r.n++; if (x.error) r.err++; r.ms += x.dur;
        byTool.set(x.name, r);
      }
      x.children.forEach(walkTools);
    };
    walkTools(sp);
    const tRows = [...byTool.values()].sort((a, b) => b.ms - a.ms).slice(0, 12);
    if (tRows.length) {
      p.append(h('h3', { text: 'Top tools in subtree' }),
        h('table', { class: 'grid' },
          h('thead', {}, h('tr', {}, h('th', { text: 'Tool' }), h('th', { class: 'num', text: 'Calls' }), h('th', { class: 'num', text: 'Time' }))),
          h('tbody', {}, tRows.map(r => h('tr', {},
            h('td', {}, r.name, r.err ? h('span', { class: 'err-fg', text: ` (${r.err}✗)` }) : null),
            h('td', { class: 'num', text: r.n }),
            h('td', { class: 'num', text: fmtMs(r.ms) }))))));
    }
  }

  // Raw JSON attributes
  if (sp.call || sp.step) {
    p.append(h('h3', { text: 'Raw data' }));
    const tree = h('div', { class: 'tree' });
    tree.append(node(null, sp.call ? sp.call : cleanStep(sp.step), false));
    p.append(tree);
  }
}

// ---------- Help and keys ----------
const KEYS = [
  ['1 / 2 / 3', 'Overview / Trajectory / Waterfall'], ['j / k', 'Next / previous step or span'], ['h / l', 'Collapse / expand span (Waterfall)'],
  ['[ / ]', 'Previous / next turn'], ['e / E', 'Next / previous failed call'], ['/', 'Search'], ['t', 'Expand all thinking'], ['r', 'Show or hide results'],
  ['x', 'Fold or unfold tool calls'], ['z / 0', 'Zoom to span / reset zoom (Waterfall)'], ['p / g', 'Critical path / squeeze gaps (Waterfall)'],
  ['i', 'Inspector'], ['c', 'Copy step as Markdown'], ['u', 'Go to parent agent'], ['?', 'This help'],
];
function keysList() { return h('div', { class: 'keys' }, KEYS.map(([k, v]) => [h('span', {}, h('kbd', { text: k })), h('span', { class: 'muted', text: v })])); }
function showHelp() {
  if (document.querySelector('.overlay')) return;
  const o = h('div', { class: 'overlay', onclick: e => { if (e.target === o) o.remove(); } },
    h('div', { class: 'box' }, h('h2', { text: 'Keyboard shortcuts', style: { marginTop: 0 } }), keysList(),
      h('p', { class: 'muted', style: { marginTop: '14px', fontSize: '12.5px' } }, 'Press ', h('kbd', { text: 'O' }), ' in dancefloor to rebuild this page. Press ', h('kbd', { text: 'S' }), ' there to write an AI summary.')));
  document.body.append(o);
}
document.addEventListener('keydown', e => {
  if (e.target instanceof Element && e.target.matches('input, textarea, select')) return;
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const ov = document.querySelector('.overlay');
  if (e.key === 'Escape') {
    if (ov) ov.remove();
    else if (S.tab === 'trajectory' && tj.root?.classList.contains('insp-open')) toggleInspector();
    else if (S.tab === 'waterfall' && wf.el.wrap?.classList.contains('insp-open')) toggleWfInspector();
    return;
  }
  if (ov) { ov.remove(); return; }
  const inTj = () => { if (S.tab !== 'trajectory') setTab('trajectory'); };
  switch (e.key) {
    case '1': setTab('overview'); break;
    case '2': setTab('trajectory'); break;
    case '3': setTab('waterfall'); break;
    case 'j': case 'ArrowDown':
      if (S.tab === 'trajectory') { moveSel(1); e.preventDefault(); }
      else if (S.tab === 'waterfall') { moveWfSel(1); e.preventDefault(); }
      break;
    case 'k': case 'ArrowUp':
      if (S.tab === 'trajectory') { moveSel(-1); e.preventDefault(); }
      else if (S.tab === 'waterfall') { moveWfSel(-1); e.preventDefault(); }
      break;
    case 'h': case 'ArrowLeft':
      if (S.tab === 'waterfall' && wf.sel) {
        if (wf.sel.children.length && !wf.collapsed.has(wf.sel.id)) { wf.collapsed.add(wf.sel.id); renderWfRows(); }
        else if (wf.sel.parentId) { const par = wf.byId.get(wf.sel.parentId); if (par) selectWfSpan(par, true); }
        e.preventDefault();
      }
      break;
    case 'l': case 'ArrowRight':
      if (S.tab === 'waterfall' && wf.sel) {
        if (wf.sel.children.length && wf.collapsed.has(wf.sel.id)) { wf.collapsed.delete(wf.sel.id); renderWfRows(); }
        else if (wf.sel.children.length) selectWfSpan(wf.sel.children[0], true);
        e.preventDefault();
      }
      break;
    case 'Enter':
      if (S.tab === 'waterfall' && wf.sel?.step) { jumpTo(wf.sel.step.ref); e.preventDefault(); }
      break;
    case 'z':
      if (S.tab === 'waterfall' && wf.sel) zoomToSpan(wf.sel);
      break;
    case '0':
      if (S.tab === 'waterfall') resetWfZoom();
      break;
    case 'p':
      if (S.tab === 'waterfall') { wf.criticalOnly = !wf.criticalOnly; wf.el.rows.classList.toggle('wf-crit-mode', wf.criticalOnly); renderWfToolbar(); }
      break;
    case 'g':
      if (S.tab === 'waterfall') { wf.squeezeGaps = !wf.squeezeGaps; wf.scale = buildWfScale(); renderWfToolbar(); renderWfAxis(); updateWfBars(); drawWfMinimap(); updateWfBrush(); }
      break;
    case ']': inTj(); nextWhere(s => s.kind === 'prompt', 1); break;
    case '[': inTj(); nextWhere(s => s.kind === 'prompt', -1); break;
    case 'e':
      if (S.tab === 'waterfall') {
        const list = wf.visible || [];
        const from = wf.sel ? list.indexOf(wf.sel) : -1;
        const found = list.slice(from + 1).find(sp => sp.error);
        if (found) selectWfSpan(found, true); else toast('No more errors below');
      } else { inTj(); nextWhere(stepHasError, 1); }
      break;
    case 'E':
      if (S.tab === 'waterfall') {
        const list = wf.visible || [];
        const from = wf.sel ? list.indexOf(wf.sel) : list.length;
        const found = [...list.slice(0, Math.max(0, from))].reverse().find(sp => sp.error);
        if (found) selectWfSpan(found, true); else toast('No more errors above');
      } else { inTj(); nextWhere(stepHasError, -1); }
      break;
    case '/':
      if (S.tab === 'waterfall') { wf.el.search?.focus(); e.preventDefault(); }
      else { inTj(); tj.search?.focus(); e.preventDefault(); }
      break;
    case 't': S.thinkOpen = !S.thinkOpen; store.set('thinkOpen', S.thinkOpen); refreshAll(); break;
    case 'r': S.show.result = !S.show.result; saveFilters(); refreshAll(); break;
    case 'x': S.collapsed = !S.collapsed; tj.stream.querySelectorAll('details.tool').forEach(d => { d.open = !S.collapsed; }); break;
    case 'i': if (S.tab === 'waterfall') toggleWfInspector(); else toggleInspector(); break;
    case 'c': if (S.tab === 'waterfall' && wf.sel?.step) copy(stepMarkdown(wf.sel.step), 'Step copied'); else if (S.sel) copy(stepMarkdown(S.sel), 'Step copied'); break;
    case 'u': { const a = byId.get(S.agent); if (a?.parent) { const sp = findSpawn(a); if (sp) jumpTo(sp.ref); else selectAgent(a.parent); } break; }
    case '?': showHelp(); break;
    default: return;
  }
});

// ---------- Boot ----------
applyTheme();
renderShell();
if (location.hash.length > 1) {
  const ref = decodeURIComponent(location.hash.slice(1));
  if (/^[^#]+#\d+$/.test(ref)) jumpTo(ref);
}
