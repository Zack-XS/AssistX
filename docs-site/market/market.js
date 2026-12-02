(function () {
  'use strict';
  var app = document.getElementById('mk-app');
  var raw = document.getElementById('mk-data');
  if (!app || !raw) return;
  var data;
  try { data = JSON.parse(raw.textContent); } catch (e) { app.textContent = 'The catalog could not be read.'; return; }

  var skills = data.skills.map(function (s) {
    s.versions = s.versions.slice().sort(function (a, b) { return a.released < b.released ? 1 : -1; });
    return s;
  });
  var state = { q: '', tag: '', kind: 'all', sort: 'name' };

  function el(tag, attrs) {
    var n = document.createElement(tag);
    if (attrs) Object.keys(attrs).forEach(function (k) {
      if (k === 'text') n.textContent = attrs[k];
      else if (k === 'class') n.className = attrs[k];
      else n.setAttribute(k, attrs[k]);
    });
    for (var i = 2; i < arguments.length; i++) {
      var c = arguments[i];
      if (c == null) continue;
      n.appendChild(typeof c === 'string' ? document.createTextNode(c) : c);
    }
    return n;
  }
  function clear(n) { while (n.firstChild) n.removeChild(n.firstChild); }
  function size(n) { return n < 1024 ? n + ' B' : (n / 1024).toFixed(1) + ' KB'; }
  function latest(s) { return s.versions[0]; }
  function badge(s) {
    return latest(s).has_scripts ? 'Has scripts (never run)' : 'Text only';
  }
  function allTags() {
    var t = {};
    skills.forEach(function (s) { s.tags.forEach(function (x) { t[x] = 1; }); });
    return Object.keys(t).sort();
  }
  function find(label) {
    for (var i = 0; i < skills.length; i++) if (skills[i].label === label) return skills[i];
    return null;
  }
  function route() {
    var h;
    try { h = decodeURIComponent(location.hash.replace(/^#\/?/, '')); } catch (e) { h = ''; }
    return h ? find(h) : null;
  }

  function matches(s) {
    var l = latest(s);
    if (state.kind === 'text' && l.has_scripts) return false;
    if (state.kind === 'scripts' && !l.has_scripts) return false;
    if (state.tag && s.tags.indexOf(state.tag) < 0) return false;
    var q = state.q.trim().toLowerCase();
    if (!q) return true;
    return (s.label + ' ' + s.description + ' ' + s.tags.join(' ')).toLowerCase().indexOf(q) >= 0;
  }

  /* ---------- list ---------- */
  function renderList() {
    clear(app);
    var search = el('input', { type: 'search', id: 'mk-q', autocomplete: 'off' });
    search.value = state.q;
    search.addEventListener('input', function () { state.q = search.value; refresh(); });

    var tagRow = el('div', { class: 'mk-chips', role: 'group', 'aria-label': 'Filter by tag' });
    [''].concat(allTags()).forEach(function (t) {
      var b = el('button', { type: 'button', class: 'mk-chip', 'aria-pressed': String(state.tag === t), text: t || 'All tags' });
      b.addEventListener('click', function () {
        state.tag = t;
        var chips = tagRow.querySelectorAll('.mk-chip');
        for (var i = 0; i < chips.length; i++) chips[i].setAttribute('aria-pressed', String(chips[i] === b));
        refresh();
      });
      tagRow.appendChild(b);
    });

    var kinds = [['all', 'All'], ['text', 'Text only'], ['scripts', 'Has scripts']];
    var kindRow = el('fieldset', { class: 'mk-kinds' }, el('legend', { text: 'Show' }));
    kinds.forEach(function (k) {
      var id = 'mk-kind-' + k[0];
      var r = el('input', { type: 'radio', name: 'mk-kind', id: id, value: k[0] });
      r.checked = state.kind === k[0];
      r.addEventListener('change', function () { state.kind = k[0]; refresh(); });
      kindRow.appendChild(el('label', { for: id, class: 'mk-kind' }, r, el('span', { text: k[1] })));
    });

    var sort = el('select', { id: 'mk-sort' },
      el('option', { value: 'name', text: 'Name' }), el('option', { value: 'new', text: 'Newest' }));
    sort.value = state.sort;
    sort.addEventListener('change', function () { state.sort = sort.value; refresh(); });

    app.appendChild(el('div', { class: 'mk-tools' },
      el('div', { class: 'mk-field' }, el('label', { for: 'mk-q', text: 'Search skills' }), search),
      el('div', { class: 'mk-field' }, el('label', { for: 'mk-sort', text: 'Sort by' }), sort),
      kindRow, tagRow));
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
    shown.sort(function (a, b) {
      if (state.sort === 'new') return latest(a).released < latest(b).released ? 1 : -1;
      return a.label < b.label ? -1 : 1;
    });
    count.textContent = shown.length === 0 ? 'No skills match.' : shown.length + (shown.length === 1 ? ' skill' : ' skills');
    shown.forEach(function (s) {
      var l = latest(s);
      var a = el('a', { href: '#/' + encodeURIComponent(s.label), class: 'mk-card-link' },
        el('span', { class: 'mk-label', text: s.label }),
        el('span', { class: 'mk-desc', text: s.description }));
      var meta = el('div', { class: 'mk-meta' },
        el('span', { class: 'mk-badge', text: badge(s) }),
        el('span', { text: 'Version ' + l.version }),
        el('span', { text: size(l.size) }),
        el('span', { text: s.tags.join(', ') }));
      list.appendChild(el('li', { class: 'mk-card' }, el('div', { class: 'mk-sample', text: 'Sample' }), a, meta));
    });
  }

  /* ---------- detail ---------- */
  function row(k, v, mono) {
    return el('div', { class: 'mk-row' }, el('dt', { text: k }), el('dd', { class: mono ? 'mk-mono' : '', text: v }));
  }
  function listOrNone(a) { return a.length ? a.join(', ') : 'none'; }

  function renderDetail(s, vi) {
    clear(app);
    var v = s.versions[vi];
    var h = el('h2', { id: 'mk-title', tabindex: '-1', text: s.label });
    app.appendChild(el('a', { href: '#', class: 'mk-back', text: 'All skills' }));
    app.appendChild(h);
    app.appendChild(el('p', { class: 'mk-sample-line', text: 'Sample skill. It is made up and cannot be installed.' }));
    app.appendChild(el('p', { text: s.description }));
    app.appendChild(el('p', { class: 'mk-identity', text: 'Publisher "' + s.publisher_claim + '" is a claim, not verified. Anyone can use any username.' }));

    var sel = el('select', { id: 'mk-ver' });
    s.versions.forEach(function (x, i) { sel.appendChild(el('option', { value: String(i), text: x.version + ' (' + x.released + ')' })); });
    sel.value = String(vi);
    sel.addEventListener('change', function () { renderDetail(s, +sel.value); var n = document.getElementById('mk-ver'); if (n) n.focus(); });
    app.appendChild(el('div', { class: 'mk-field' }, el('label', { for: 'mk-ver', text: 'Version' }), sel));

    app.appendChild(el('h3', { text: 'This version' }));
    app.appendChild(el('dl', { class: 'mk-dl' },
      row('Released', v.released), row('Size', size(v.size)), row('Files', String(v.files)),
      row('License', s.license || 'not stated'), row('Scripts', v.has_scripts ? 'Yes. Scripts never run in this version.' : 'None. Text only.'),
      row('Bundle hash (sample, made up)', v.sha256, true), row('Signature', v.signature ? 'present' : 'unsigned'),
      row('What changed', v.changelog || 'not stated')));

    app.appendChild(el('h3', { text: 'It asks for' }));
    app.appendChild(el('p', { class: 'mk-small', text: 'These are the publisher\u2019s requests. Asking does not grant anything. This version of the assistant grants no tools, hosts or folders to an imported skill.' }));
    app.appendChild(el('dl', { class: 'mk-dl' },
      row('Tools', listOrNone(v.requests.tools)), row('Web hosts', listOrNone(v.requests.hosts)), row('Folders', listOrNone(v.requests.paths))));
    var warns = [];
    if (v.has_scripts) warns.push('Contains scripts. They never run.');
    if (v.requests.hosts.length) warns.push('Wants to reach other web hosts.');
    if (v.requests.paths.length) warns.push('Wants to use folders on your computer.');
    if (warns.length) {
      var ul = el('ul', { class: 'mk-warn' });
      warns.forEach(function (w) { ul.appendChild(el('li', { text: 'Warning: ' + w })); });
      app.appendChild(ul);
    }

    function copier(id, labelText, value, btnText) {
      var f = el('input', { type: 'text', id: id, readonly: 'readonly' });
      f.value = value;
      var st = el('p', { class: 'mk-small', role: 'status', 'aria-live': 'polite' });
      var b = el('button', { type: 'button', class: 'mk-btn', text: btnText });
      b.addEventListener('click', function () {
        var done = function () { st.textContent = 'Copied. Nothing was installed.'; };
        var manual = function () { f.select(); st.textContent = 'Select the text and copy it.'; };
        if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(value).then(done, manual);
        else { f.select(); try { document.execCommand('copy') ? done() : manual(); } catch (e) { manual(); } }
      });
      app.appendChild(el('div', { class: 'mk-field' }, el('label', { for: id, text: labelText }), f));
      app.appendChild(b);
      app.appendChild(st);
    }
    app.appendChild(el('h3', { text: 'Install' }));
    app.appendChild(el('p', { text: 'This website cannot install anything. Install is a call to your own assistant\u2019s server with the owner token. There is no install screen in the app yet.' }));
    copier('mk-link', 'SKILL.md address (url)', v.url, 'Copy address');
    copier('mk-hash', 'Bundle hash (sha256)', v.sha256, 'Copy hash');
    var steps = el('ol', { class: 'mk-steps' });
    ['Send POST /v1/skills/import-url with the owner token. Give url and sha256 as two separate fields.', 'The server fetches that one SKILL.md and puts it in quarantine. Nothing is used yet.', 'Read the preview from GET /v1/skills/{id}.', 'Approve with POST /v1/skills/{id}/approve and the bundle hash you saw, or reject.'].forEach(function (t) { steps.appendChild(el('li', { text: t })); });
    app.appendChild(steps);
    app.appendChild(el('p', { class: 'mk-small', text: 'The bundle hash is not the output of sha256sum. It is the SHA-256 of the text SKILL.md, a zero byte, the file hash, and a newline. The preview shows it, or leave sha256 out and read it from the preview. The address and hashes in this sample are made up and do not exist.' }));
    h.focus();
  }

  function show(moved) {
    var s = route();
    if (s) renderDetail(s, 0);
    else {
      renderList();
      if (moved) { var q = document.getElementById('mk-q'); if (q) q.focus(); }
    }
    if (moved) window.scrollTo(0, 0);
  }
  window.addEventListener('hashchange', function () { show(true); });
  show(false);
})();
