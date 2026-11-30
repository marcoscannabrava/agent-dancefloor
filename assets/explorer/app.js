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
      tabBtn('overview', 'Overview', '1'), tabBtn('trajectory', 'Trajectory', '2')),
    h('button', { class: 'iconbtn', title: 'Theme', onclick: cycleTheme, text: 'Theme' }),
    h('button', { class: 'iconbtn', title: 'Keyboard shortcuts (?)', onclick: showHelp, text: '?' }));
  views.overview = h('main', { class: 'view', id: 'ov' });
  views.trajectory = h('main', { class: 'view', id: 'tj', style: { overflow: 'hidden' } });
  app.append(top, views.overview, views.trajectory);
  renderOverview();
  renderTrajectory();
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
  const p = h('section', { class: 'panel' }, h('h2', { text: 'Timeline' }));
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
  tj.outline = h('nav', { class: 'outline' });
  tj.toolbar = h('div', { class: 'toolbar' });
  tj.ribbon = h('canvas', { class: 'ribbon', height: 14, title: 'Map of the steps. Click to jump.' });
  tj.stream = h('div', { class: 'stream', tabindex: -1 });
  tj.insp = h('aside', { class: 'insp' });
  tj.root.append(tj.outline, h('section', { class: 'stream-wrap' }, tj.toolbar, tj.ribbon, tj.stream), tj.insp);
  v.append(tj.root);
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
addEventListener('resize', () => { if (S.tab === 'trajectory') drawRibbon(); });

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

// ---------- Help and keys ----------
const KEYS = [
  ['1 / 2', 'Overview / Trajectory'], ['j / k', 'Next / previous step'], ['[ / ]', 'Previous / next turn'],
  ['e / E', 'Next / previous failed call'], ['/', 'Search'], ['t', 'Expand all thinking'], ['r', 'Show or hide results'],
  ['x', 'Fold or unfold tool calls'], ['i', 'Inspector'], ['c', 'Copy step as Markdown'], ['u', 'Go to parent agent'], ['?', 'This help'],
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
  if (e.key === 'Escape') { if (ov) ov.remove(); else if (tj.root?.classList.contains('insp-open')) toggleInspector(); return; }
  if (ov) { ov.remove(); return; }
  const inTj = () => { if (S.tab !== 'trajectory') setTab('trajectory'); };
  switch (e.key) {
    case '1': setTab('overview'); break;
    case '2': setTab('trajectory'); break;
    case 'j': case 'ArrowDown': if (S.tab === 'trajectory') { moveSel(1); e.preventDefault(); } break;
    case 'k': case 'ArrowUp': if (S.tab === 'trajectory') { moveSel(-1); e.preventDefault(); } break;
    case ']': inTj(); nextWhere(s => s.kind === 'prompt', 1); break;
    case '[': inTj(); nextWhere(s => s.kind === 'prompt', -1); break;
    case 'e': inTj(); nextWhere(stepHasError, 1); break;
    case 'E': inTj(); nextWhere(stepHasError, -1); break;
    case '/': inTj(); tj.search?.focus(); e.preventDefault(); break;
    case 't': S.thinkOpen = !S.thinkOpen; store.set('thinkOpen', S.thinkOpen); refreshAll(); break;
    case 'r': S.show.result = !S.show.result; saveFilters(); refreshAll(); break;
    case 'x': S.collapsed = !S.collapsed; tj.stream.querySelectorAll('details.tool').forEach(d => { d.open = !S.collapsed; }); break;
    case 'i': toggleInspector(); break;
    case 'c': if (S.sel) copy(stepMarkdown(S.sel), 'Step copied'); break;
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
