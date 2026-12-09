// blastmap explorer: the same analysis as the CLI (blastmap-core compiled to
// WebAssembly), over the snapshot in data/. State lives in the URL hash:
// #p=<provider>&s=<all|dns|cdn|hosting>&site=<domain>.
import init, { Snapshot } from './pkg/blastmap_wasm.js';

const $ = (id) => document.getElementById(id);
const fmt = new Intl.NumberFormat('en');
const pct = (x) => `${(100 * x).toFixed(1)}%`;

/** Builds an element: h('td', {class: 'x'}, 'text', child…). Text is always text. */
function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'style') el.setAttribute('style', v);
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat()) if (kid != null && kid !== false) el.append(kid instanceof Node ? kid : String(kid));
  return el;
}

/** replaceChildren without the nulls of conditional parts. */
const put = (el, ...kids) => el.replaceChildren(...kids.flat().filter((k) => k != null && k !== false));

const S = { snap: null, total: 0, service: 'all', provider: null, site: null, providers: [], showAll: false };

function readHash() {
  const p = new URLSearchParams(location.hash.slice(1));
  S.service = ['all', 'dns', 'cdn', 'hosting'].includes(p.get('s')) ? p.get('s') : 'all';
  S.provider = p.get('p');
  S.site = p.get('site');
}
function writeHash() {
  const p = new URLSearchParams();
  if (S.provider) p.set('p', S.provider);
  if (S.service !== 'all') p.set('s', S.service);
  if (S.site) p.set('site', S.site);
  history.replaceState(null, '', `#${p}`);
}

function bar(row, cls = 'bar') {
  const w = (n) => `width:${(100 * n / Math.max(S.total, 1)).toFixed(2)}%`;
  return h('span', { class: cls, 'aria-hidden': 'true' },
    h('span', { class: 'direct', style: w(row.direct) }),
    h('span', { class: 'indirect', style: w(row.indirect) }),
    h('span', { class: 'own', style: w(row.own) }));
}

function renderSummary() {
  const s = JSON.parse(S.snap.summary());
  const m = s.manifest;
  S.total = s.sites;
  $('k-sites').textContent = fmt.format(s.sites);
  $('k-sites-n').textContent = `${m.list}, top ${fmt.format(m.top)}`;
  $('k-crit').textContent = `${fmt.format(s.critical_any)} · ${pct(s.critical_any / s.sites)}`;
  $('k-dns').textContent = fmt.format(s.dns_single_third_party);
  $('k-dns-n').textContent = `${fmt.format(s.dns_redundant)} spread DNS across providers`;
  const day = m.finished_at.slice(0, 10);
  $('snapshot').textContent = `${m.list} · top ${fmt.format(m.top)} · ${day} · ${m.tls ? 'with TLS' : 'no TLS'}`;
  $('snapshot').title = `Measured ${m.started_at} – ${m.finished_at}\nVantage: ${m.vantage}\nResolver: ${m.resolver}\nAS table: ${m.asn_table}\nCatalogue: ${m.catalog}`;
}

function renderProviders() {
  S.providers = JSON.parse(S.snap.providers(S.service));
  const top = S.providers[0];
  if (S.service === 'all' && top) {
    $('k-top').textContent = pct(top.share);
    $('k-top-n').textContent = `${top.name} down`;
  }
  for (const b of document.querySelectorAll('.seg button')) b.setAttribute('aria-checked', String(b.dataset.s === S.service));
  const list = $('plist');
  list.replaceChildren(...S.providers.slice(0, 80).map((p) => h('li', {},
    h('button', { 'aria-current': String(p.id === S.provider), onclick: () => { S.provider = p.id; S.showAll = false; update(); } },
      h('span', { class: 'n' }, p.name, p.kind === 'zone' || p.kind === 'network' ? h('small', {}, p.kind) : null),
      h('span', { class: 'v' }, `${pct(p.share)} · ${fmt.format(p.affected)}`),
      bar(p)))));
  if (!S.providers.some((p) => p.id === S.provider)) S.provider = top ? top.id : null;
}

const SERVICE = { dns: 'DNS', cdn: 'CDN', hosting: 'hosting' };

function renderRadius() {
  const main = $('radius');
  if (!S.provider) { main.replaceChildren(h('p', { class: 'empty' }, 'No provider in this snapshot takes a site down for this service.')); return; }
  const { radius: r, names } = JSON.parse(S.snap.radius(S.provider, S.service));
  const name = (id) => names[id] || id;
  const affected = r.affected;
  const row = { direct: affected.filter((a) => a.direct && !a.own).length, indirect: affected.filter((a) => !a.direct).length, own: affected.filter((a) => a.own).length };
  const by = {};
  for (const a of affected) by[a.service] = (by[a.service] || 0) + 1;
  const scope = S.service === 'all' ? '' : ` ${SERVICE[S.service]}`;

  const rows = (S.showAll ? affected : affected.slice(0, 100)).map((a) => h('tr', {},
    h('td', { class: 'rank' }, a.rank != null ? `#${a.rank}` : ''),
    h('td', {}, h('button', { class: 'linkish', onclick: () => { S.site = a.site; update(); } }, a.site)),
    h('td', { class: 'via' }, `${SERVICE[a.service]} via ${a.through.map(name).join(' + ')}`),
    h('td', {}, h('span', { class: `tag ${a.own ? 'own' : a.direct ? 'direct' : 'indirect'}` }, a.own ? 'its own' : a.direct ? 'direct' : 'through another provider'))));

  put(main,
    h('h1', {}, `If ${name(S.provider)}${scope} goes down`),
    h('div', { class: 'headline' }, h('b', {}, pct(affected.length / Math.max(r.sites, 1))), h('span', {}, `${fmt.format(affected.length)} of ${fmt.format(r.sites)} sites fail`)),
    h('div', { class: 'bigbar', role: 'img', 'aria-label': `${row.direct} direct, ${row.indirect} through another provider, ${row.own} its own sites` },
      h('span', { class: 'direct', style: `width:${100 * row.direct / r.sites}%;background:var(--accent)` }),
      h('span', { class: 'indirect', style: `width:${100 * row.indirect / r.sites}%;background:var(--amber)` }),
      h('span', { class: 'own', style: `width:${100 * row.own / r.sites}%;background:var(--gray)` })),
    h('div', { class: 'chips' },
      h('span', { class: 'tag direct' }, `${fmt.format(row.direct)} direct`),
      h('span', { class: 'tag indirect' }, `${fmt.format(row.indirect)} through another provider`),
      h('span', { class: 'tag own' }, `${fmt.format(row.own)} its own sites`),
      ...Object.entries(by).map(([s, n]) => h('span', { class: 'tag' }, `${fmt.format(n)} via ${SERVICE[s]}`))),
    h('p', { class: 'sub' }, 'A site fails when every provider it uses for DNS, CDN or hosting has failed. Certificate authorities are left out: certificates already issued keep working.'),
    r.cascade.length ? h('h3', {}, `Providers that fail with it (${r.cascade.length})`) : null,
    r.cascade.length ? h('ul', { class: 'cascade' }, r.cascade.map((c) => h('li', {},
      h('b', {}, name(c.provider)), ` loses ${c.services.map((s) => SERVICE[s]).join(' and ')} `,
      h('span', {}, `— the DNS of ${c.zone} runs on ${c.through.map(name).join(' + ')}`)))) : null,
    h('h3', {}, `Sites that fail (${fmt.format(affected.length)})`),
    affected.length ? h('table', {}, h('thead', {}, h('tr', {}, h('th', {}, 'Rank'), h('th', {}, 'Site'), h('th', {}, 'Fails through'), h('th', {}, ''))), h('tbody', {}, rows))
      : h('p', { class: 'empty' }, 'No site in this snapshot fails.'),
    !S.showAll && affected.length > 100 ? h('button', { class: 'more', onclick: () => { S.showAll = true; renderRadius(); } }, `Show all ${fmt.format(affected.length)}`) : null,
  );
}

const DEP = {
  critical: ['▲', 'one third party'], redundant: ['✓', 'redundant'], private: ['●', 'its own'],
  unattributed: ['?', 'unattributed'], none: ['–', 'none found'],
};
const PARTY = { private: 'own', third: 'third party', unknown: 'not attributed' };

function renderSite() {
  const box = $('explain');
  if (!S.site) return;
  let x;
  try { x = JSON.parse(S.snap.explain(S.site)); } catch (e) {
    box.replaceChildren(h('p', { class: 'empty' }, `${S.site} is not in this snapshot (the top ${fmt.format(S.total)} sites of its list).`));
    return;
  }
  $('q').value = x.site;
  const order = ['dns', 'cdn', 'hosting', 'ca'];
  const svcs = x.services.sort((a, b) => order.indexOf(a.service) - order.indexOf(b.service));
  put(box,
    h('h2', {}, x.site),
    h('p', { class: 'meta' }, [x.rank != null ? `#${x.rank} in the list` : null, x.web_name ? `web front ${x.web_name}` : null].filter(Boolean).join(' · ')),
    ...svcs.map((s) => h('section', { class: 'svc' },
      h('header', {}, h('b', {}, s.service === 'ca' ? 'Certificate' : SERVICE[s.service]),
        h('span', { class: `dep ${s.dependence}` }, `${DEP[s.dependence][0]} ${DEP[s.dependence][1]}`)),
      ...s.uses.map((u) => h('div', { class: 'use' },
        h('span', { class: 'who' }, u.name), ' ', h('span', { class: 'party' }, PARTY[u.party]),
        h('div', { class: 'ev' }, u.evidence.join(', ')))))),
    h('h3', {}, 'Single points of failure'),
    x.single_points_of_failure.length
      ? h('ul', { class: 'spof' }, x.single_points_of_failure.map((p) => {
        const n = (id) => p.names[id] || id;
        const how = [`${SERVICE[p.spof.service]} goes through ${p.spof.through.map(n).join(' + ')}`,
          ...p.spof.cascade.map((c) => `${n(c.provider)} loses ${c.services.map((s) => SERVICE[s]).join(' and ')}: the DNS of ${c.zone} runs on ${c.through.map(n).join(' + ')}`)];
        return h('li', {},
          h('button', { onclick: () => { S.provider = p.provider; S.service = 'all'; update(); } }, p.name),
          h('span', {}, how.join('. ')));
      }))
      : h('p', { class: 'ok-line' }, '✓ No single provider takes it down.'),
    x.errors.length ? h('p', { class: 'meta' }, `Lookup errors: ${x.errors.join('; ')}`) : null,
  );
}

function update() {
  renderProviders();
  renderRadius();
  renderSite();
  writeHash();
}

async function main() {
  try {
    await init();
    const [m, o] = await Promise.all([fetch('data/manifest.json').then((r) => r.text()), fetch('data/observations.jsonl').then((r) => r.text())]);
    S.snap = new Snapshot(m, o);
  } catch (e) {
    $('radius').replaceChildren(h('p', { class: 'empty' }, `The snapshot could not be loaded: ${e.message || e}`));
    return;
  }
  readHash();
  renderSummary();
  const names = JSON.parse(S.snap.site_names());
  $('sites').replaceChildren(...names.map(([n]) => h('option', { value: n })));
  for (const b of document.querySelectorAll('.seg button')) b.addEventListener('click', () => { S.service = b.dataset.s; S.showAll = false; update(); });
  $('q').addEventListener('change', (e) => { S.site = e.target.value.trim().toLowerCase(); update(); });
  $('q').addEventListener('keydown', (e) => { if (e.key === 'Enter') { S.site = e.target.value.trim().toLowerCase(); update(); } });
  window.addEventListener('hashchange', () => { readHash(); update(); });
  update();
}

$('theme').addEventListener('click', () => {
  const th = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
  document.documentElement.dataset.theme = th;
  try { localStorage.setItem('blastmap-theme', th); } catch { /* storage unavailable */ }
});

main();
