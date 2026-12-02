(function () {
  'use strict';
  // The one place to change where the list comes from. Must end with a slash.
  var RAW_BASE = 'https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/';
  var LOCAL_CATALOG = 'data/catalog.json';

  var app = document.getElementById('mk-app');
  var source = document.getElementById('mk-source');
  if (!app || !source) return;
  var skills = [];
  var state = { q: '', tag: '' };

  function el(tag, attrs) {
    var n = document.createElement(tag);
    if (attrs) Object.keys(attrs).forEach(function (k) {
      if (k === 'text') n.textContent = attrs[k];
      else if (k === 'class') n.className = attrs[k];
      else n.setAttribute(k, attrs[k]);
    });
    for (var i = 2; i < arguments.length; i++) if (arguments[i]) n.appendChild(arguments[i]);
    return n;
  }
  function clear(n) { while (n.firstChild) n.removeChild(n.firstChild); }
  function size(n) { return n < 1024 ? n + ' B' : (n / 1024).toFixed(1) + ' KB'; }
  function rawUrl(s) { return RAW_BASE + s.path; }

  /* ---------- loading ---------- */
  function getJson(url) {
    return fetch(url, { cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' }).then(function (r) {
      if (!r.ok) throw new Error('HTTP ' + r.status);
      return r.json();
    });
  }
  function isText(v) { return typeof v === 'string' && v.length > 0; }
  function clean(data) {
    if (!data || data.format !== 1 || !Array.isArray(data.skills)) throw new Error('not a format 1 catalog');
    var ok = data.skills.filter(function (s) {
      return s && isText(s.id) && /^[a-z0-9-]{1,64}$/.test(s.id) && isText(s.description) && isText(s.version) &&
        isText(s.author) && s.path === 'skills/' + s.id + '/SKILL.md' && /^[0-9a-f]{64}$/.test(s.sha256) &&
        typeof s.size === 'number' && Array.isArray(s.tags) && s.requests && Array.isArray(s.requests.tools) &&
        Array.isArray(s.requests.hosts) && Array.isArray(s.requests.paths);
    });
    ok.sort(function (a, b) { return a.id < b.id ? -1 : 1; });
    return ok;
  }
  function load() {
    var remote = RAW_BASE + 'catalog.json';
    return getJson(remote).then(clean).then(
      function (list) { return { list: list, from: 'GitHub' }; },
      function () {
        return getJson(LOCAL_CATALOG).then(clean).then(function (list) {
          return { list: list, from: 'the copy on this site (GitHub could not be reached)' };
        });
      });
  }

  /* ---------- list ---------- */
  function tags() {
    var t = {};
    skills.forEach(function (s) { s.tags.forEach(function (x) { t[x] = 1; }); });
    return Object.keys(t).sort();
  }
  function matches(s) {
    if (state.tag && s.tags.indexOf(state.tag) < 0) return false;
    var q = state.q.trim().toLowerCase();
    return !q || (s.id + ' ' + s.description + ' ' + s.tags.join(' ') + ' ' + s.author).toLowerCase().indexOf(q) >= 0;
  }
  function renderList() {
    clear(app);
    var search = el('input', { type: 'search', id: 'mk-q', autocomplete: 'off' });
    search.value = state.q;
    search.addEventListener('input', function () { state.q = search.value; refresh(); });
    var chips = el('div', { class: 'mk-chips', role: 'group', 'aria-label': 'Filter by tag' });
    [''].concat(tags()).forEach(function (t) {
      var b = el('button', { type: 'button', class: 'mk-chip', 'aria-pressed': String(state.tag === t), text: t || 'All' });
      b.addEventListener('click', function () {
        state.tag = t;
        var all = chips.querySelectorAll('.mk-chip');
        for (var i = 0; i < all.length; i++) all[i].setAttribute('aria-pressed', String(all[i] === b));
        refresh();
      });
      chips.appendChild(b);
    });
    app.appendChild(el('div', { class: 'mk-tools' },
      el('div', { class: 'mk-field' }, el('label', { for: 'mk-q', text: 'Search' }), search), chips));
    app.appendChild(el('p', { id: 'mk-count', class: 'mk-count', role: 'status', 'aria-live': 'polite' }));
    app.appendChild(el('ul', { id: 'mk-list', class: 'mk-list' }));
    refresh();
  }
  function refresh() {
    var list = document.getElementById('mk-list');
    var count = document.getElementById('mk-count');
    if (!list) return;
    clear(list);
    var shown = skills.filter(matches);
    count.textContent = shown.length === 0 ? 'No skills match.' : shown.length + (shown.length === 1 ? ' skill' : ' skills');
    shown.forEach(function (s) {
      var head = el('span', { class: 'mk-label', text: s.id });
      var a = el('a', { href: '#/' + encodeURIComponent(s.id), class: 'mk-card-link' }, head,
        el('span', { class: 'mk-desc', text: s.description }));
      var meta = el('div', { class: 'mk-meta' }, el('span', { text: 'v' + s.version }), el('span', { text: s.tags.join(', ') }));
      var kids = [a, meta];
      if (s.sample) kids.unshift(el('span', { class: 'mk-sample', text: 'Sample' }));
      list.appendChild(el.apply(null, ['li', { class: 'mk-card' }].concat(kids)));
    });
  }

  /* ---------- detail ---------- */
  function row(k, v, mono) {
    return el('div', { class: 'mk-row' }, el('dt', { text: k }), el('dd', { class: mono ? 'mk-mono' : '', text: v }));
  }
  function none(a) { return a.length ? a.join(', ') : 'none'; }
  function copier(id, label, value) {
    var f = el('input', { type: 'text', id: id, readonly: 'readonly' });
    f.value = value;
    return el('div', { class: 'mk-field' }, el('label', { for: id, text: label }), f);
  }
  function renderDetail(s) {
    clear(app);
    var h = el('h2', { id: 'mk-title', tabindex: '-1', text: s.id });
    app.appendChild(el('a', { href: '#', class: 'mk-back', text: 'All skills' }));
    app.appendChild(h);
    if (s.sample) app.appendChild(el('p', { class: 'mk-small', text: 'Sample skill. It is made up to show the page.' }));
    app.appendChild(el('p', { text: s.description }));
    app.appendChild(el('p', { class: 'mk-small', text: 'Author "' + s.author + '" is a claim, not verified. Anyone can use any username.' }));
    app.appendChild(el('dl', { class: 'mk-dl' },
      row('Version', s.version + (s.released ? ' (' + s.released + ')' : '')), row('Size', size(s.size)),
      row('License', s.license || 'not stated'), row('Scripts', 'None. Text only.'),
      row('Tools asked for', none(s.requests.tools)), row('Web hosts asked for', none(s.requests.hosts)),
      row('Folders asked for', none(s.requests.paths)), row('What changed', s.changelog || 'not stated')));
    app.appendChild(el('p', { class: 'mk-small', text: 'Asking grants nothing. An imported skill is only text.' }));

    app.appendChild(el('h3', { text: 'Install link' }));
    app.appendChild(el('p', { text: 'This website cannot install anything. Give both values to your own assistant. It keeps the skill aside until you approve it.' }));
    var url = rawUrl(s);
    app.appendChild(copier('mk-url', 'SKILL.md address', url));
    app.appendChild(copier('mk-hash', 'Bundle hash', s.sha256));
    var st = el('p', { class: 'mk-small', role: 'status', 'aria-live': 'polite' });
    var b = el('button', { type: 'button', class: 'mk-btn', text: 'Copy install link' });
    b.addEventListener('click', function () {
      var value = url + '\nsha256: ' + s.sha256;
      var done = function () { st.textContent = 'Copied. Nothing was installed.'; };
      var manual = function () { document.getElementById('mk-url').select(); st.textContent = 'Select the text and copy it.'; };
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(value).then(done, manual);
      else manual();
    });
    app.appendChild(b);
    app.appendChild(st);
    app.appendChild(el('p', { class: 'mk-small', text: 'The bundle hash is not sha256sum of the file. It is the SHA-256 of the text SKILL.md, a zero byte, the file hash and a newline.' }));
    h.focus();
  }

  function route() {
    var id;
    try { id = decodeURIComponent(location.hash.replace(/^#\/?/, '')); } catch (e) { id = ''; }
    for (var i = 0; i < skills.length; i++) if (skills[i].id === id) return skills[i];
    return null;
  }
  function show(moved) {
    var s = route();
    if (s) renderDetail(s); else renderList();
    if (moved) window.scrollTo(0, 0);
  }

  load().then(function (r) {
    skills = r.list;
    source.textContent = 'Loaded from ' + r.from + '.';
    window.addEventListener('hashchange', function () { show(true); });
    show(false);
  }, function () {
    source.textContent = 'The list could not be loaded from GitHub or from this site. Reload to try again.';
  });
})();
