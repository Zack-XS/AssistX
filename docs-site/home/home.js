// AssistX home page. Everything here is extra: without it the page reads the
// same. Under reduced motion nothing plays on its own; the sample requests and
// the approval card still answer a click, at once.
(function () {
  'use strict';
  var root = document.documentElement;
  var rm = window.matchMedia ? window.matchMedia('(prefers-reduced-motion: reduce)') : null;
  function calm() { return !root.classList.contains('motion') || !!(rm && rm.matches); }
  root.classList.add('hm-ready');

  function $(s, el) { return (el || document).querySelector(s); }
  function $$(s, el) { return Array.prototype.slice.call((el || document).querySelectorAll(s)); }
  function clamp(v, a, b) { return v < a ? a : v > b ? b : v; }
  function make(tag, cls, html) { var e = document.createElement(tag); if (cls) e.className = cls; if (html != null) e.innerHTML = html; return e; }
  var hasIO = 'IntersectionObserver' in window;

  // One frame loop for everything that follows the scroll.
  var onScroll = [], queued = false;
  function frame() { queued = false; for (var i = 0; i < onScroll.length; i++) onScroll[i](); }
  function queue() { if (!queued) { queued = true; requestAnimationFrame(frame); } }
  addEventListener('scroll', queue, { passive: true });
  addEventListener('resize', queue);

  // The bar turns frosted once the page moves.
  var nav = $('.hm-nav');
  if (nav) onScroll.push(function () { nav.classList.toggle('is-stuck', scrollY > 8); });

  // Sections rise in as they come into view, a little apart.
  var reveal = $$('[data-r]');
  if (hasIO && !calm()) {
    var rio = new IntersectionObserver(function (es) {
      var n = 0;
      es.forEach(function (e) {
        if (!e.isIntersecting) return;
        var el = e.target;
        el.style.transitionDelay = (n++ * 80) + 'ms';
        el.classList.add('is-in');
        rio.unobserve(el);
        setTimeout(function () { el.style.transitionDelay = ''; }, 1800);
      });
    }, { rootMargin: '0px 0px -8% 0px' });
    reveal.forEach(function (el) { rio.observe(el); });
  } else {
    reveal.forEach(function (el) { el.classList.add('is-in'); });
  }

  // Moving parts stop when they are off screen.
  function whenSeen(el, fn, opts) {
    if (!el || !hasIO) return;
    new IntersectionObserver(function (es) { fn(es[0].isIntersecting); }, opts || {}).observe(el);
  }

  // Hero: the phone settles into place over the first scroll.
  var fig = $('.hm-phone-fig');
  if (fig && !calm()) onScroll.push(function () { fig.style.setProperty('--hm-rise', clamp(scrollY / 440, 0, 1).toFixed(3)); });

  // Memory: the paragraph lights up word by word as it scrolls through.
  var lit = $('[data-lit]');
  if (lit && !calm()) onScroll.push(function () {
    var r = lit.getBoundingClientRect(), vh = innerHeight;
    if (r.bottom < -vh || r.top > vh * 2) return;
    lit.style.setProperty('--p', clamp((vh * 0.88 - r.top) / (r.height + vh * 0.42), 0, 1).toFixed(3));
  });

  var day = $('[data-day]');
  if (day) runDay(day);
  var demo = $('[data-demo]');
  if (demo) runChat(demo);
  approvals();
  marquee();
  gallery();
  whenSeen($('.dv-stage'), function (on) { $('.dv-stage').classList.toggle('is-off', !on); });
  queue();

  // ---- The sample day: the dial follows the scroll, one moment at a time.
  function runDay(sec) {
    var track = $('.hm-day-track', sec), stage = $('.hm-day-stage', sec);
    var hand = $('.hm-d-hand', sec), done = $('.hm-d-done', sec);
    var time = $('.hm-dial-time', sec), dayName = $('.hm-dial-day', sec);
    var items = $$('.hm-moment', sec), marks = $$('.hm-d-mk', sec), dots = $$('.hm-day-dots i', sec);
    if (calm() || !track || !hand || !items.length) return;
    var at = items.map(function (li) { return +li.getAttribute('data-at'); });
    var from = +sec.getAttribute('data-from'), to = +sec.getAttribute('data-to');
    var stops = [from].concat(at, [to]);
    sec.classList.add('day-live');
    var cur = null, target = from, raf = 0, shown = null;
    function progress() {
      var r = track.getBoundingClientRect(), span = r.height - innerHeight;
      return span > 0 ? clamp(-r.top / span, 0, 1) : 0;
    }
    // Each moment gets the same stretch of scroll, and the hand rests at each one.
    function timeAt(p) {
      var n = stops.length - 1, x = p * n, i = Math.min(n - 1, Math.floor(x)), f = clamp((x - i - 0.2) / 0.6, 0, 1);
      f = f * f * (3 - 2 * f);
      return stops[i] + (stops[i + 1] - stops[i]) * f;
    }
    function hhmm(m) {
      m = Math.round(m) % 1440;
      var h = Math.floor(m / 60), mm = m % 60;
      return (h < 10 ? '0' : '') + h + ':' + (mm < 10 ? '0' : '') + mm;
    }
    var night = false;
    // The bar goes dark too while the night stage is under it.
    function navNight() {
      if (!nav) return;
      var r = track.getBoundingClientRect(), h = nav.getBoundingClientRect().height;
      nav.classList.toggle('is-night', night && r.top <= 0 && r.bottom > h);
    }
    function paint(m) {
      hand.style.transform = 'rotate(' + ((m % 1440) / 1440 * 360).toFixed(2) + 'deg)';
      done.setAttribute('stroke-dasharray', Math.max(0, m - from).toFixed(1) + ' 1440');
      time.textContent = hhmm(m);
      dayName.textContent = m < 1440 ? 'Sunday' : 'Monday';
      // Night from 22:00 to the end. The day opens at 06:30, still in quiet hours,
      // but going dark for its first half hour would only flash.
      night = Math.round(m) >= 1320;
      stage.classList.toggle('is-night', night);
      navNight();
      var on = -1;
      for (var i = 0; i < at.length; i++) if (m >= at[i] - 0.5) on = i;
      if (on === shown) return;
      shown = on;
      var show = Math.max(0, on);
      items.forEach(function (li, i) {
        li.classList.toggle('is-on', i === show);
        li.classList.toggle('is-past', i <= on);
        if (i === show) li.setAttribute('aria-current', 'step'); else li.removeAttribute('aria-current');
      });
      marks.forEach(function (c, i) { c.classList.toggle('is-past', i <= on); c.classList.toggle('is-on', i === on); });
      dots.forEach(function (d, i) { d.classList.toggle('is-past', i <= on); d.classList.toggle('is-on', i === show); });
    }
    function step() {
      raf = 0;
      var d = target - cur;
      if (Math.abs(d) < 0.05) cur = target; else { cur += d * 0.16; raf = requestAnimationFrame(step); }
      paint(cur);
    }
    onScroll.push(function () {
      var r = sec.getBoundingClientRect();
      navNight();
      if (r.bottom < -80 || r.top > innerHeight + 80) return;
      target = timeAt(progress());
      if (cur === null) { cur = target; paint(cur); } else if (!raf) raf = requestAnimationFrame(step);
    });
  }

  // ---- The hero chat: plays each sample scene on the phone, with the server's
  // events beside it. Scenes come from <template id="hm-scenes">.
  function runChat(stage) {
    var tpl = $('#hm-scenes');
    if (!tpl || !tpl.content) return;
    var scenes = $$('.hm-scene', tpl.content);
    var msgs = $('.hm-msgs', stage), comp = $('.hm-composer', stage), typed = $('.hm-typed', stage);
    var lines = $('.hm-stream-lines', stage), rings = $('.hm-rings', stage), picks = $$('.hm-pick', stage);
    if (!scenes.length || !msgs || !comp || !typed) return;
    var STOP = {}, run = 0, seq = 1040 + (lines ? lines.children.length : 0), visible = false, waiters = [];

    // The chat plays while at least half of the phone is on screen.
    var phoneEl = $('.hm-phone', stage) || comp, navH = nav ? nav.getBoundingClientRect().height : 0;
    onScroll.push(function () {
      var r = phoneEl.getBoundingClientRect();
      var on = r.height > 0 && (Math.min(r.bottom, innerHeight) - Math.max(r.top, navH)) / r.height >= 0.5;
      if (on === visible) return;
      visible = on;
      if (on) { var w = waiters; waiters = []; w.forEach(function (f) { f(); }); }
    });

    // A wait that stops while the phone is off screen or the tab is hidden, and
    // gives up when a newer run starts.
    function wait(ms, tok) {
      return new Promise(function (res, rej) {
        var left = ms, last = 0;
        function tick(now) {
          if (tok !== run) return rej(STOP);
          if (last) left -= Math.min(now - last, 50);
          last = now;
          if (left <= 0) return res();
          if (!visible) { last = 0; waiters.push(function () { requestAnimationFrame(tick); }); return; }
          requestAnimationFrame(tick);
        }
        requestAnimationFrame(tick);
      });
    }
    function down() {
      if (msgs.scrollTo) msgs.scrollTo({ top: msgs.scrollHeight, behavior: calm() ? 'auto' : 'smooth' });
      else msgs.scrollTop = msgs.scrollHeight;
    }
    function add(node, fresh) { if (fresh) node.classList.add('is-new'); msgs.appendChild(node); down(); return node; }
    function line(k, d) {
      if (!lines) return;
      seq++;
      var li = make('li', calm() ? '' : 'is-new', '<span class="hm-s-seq"></span><span class="hm-s-k"></span><span class="hm-s-d"></span>');
      li.children[0].textContent = seq;
      li.children[1].textContent = k;
      li.children[2].textContent = d || '';
      lines.appendChild(li);
      while (lines.children.length > 14) lines.removeChild(lines.firstChild);
    }
    function pulse() {
      if (!rings || calm()) return;
      rings.classList.remove('is-pulse');
      rings.getBoundingClientRect();
      rings.classList.add('is-pulse');
    }
    function setPick(i, p) {
      picks.forEach(function (b, j) {
        b.setAttribute('aria-pressed', j === i ? 'true' : 'false');
        var bar = b.querySelector('.hm-pick-bar i');
        if (bar) bar.style.setProperty('--prog', j === i ? p.toFixed(3) : '0');
      });
    }
    function resetComposer() { typed.textContent = ''; comp.classList.remove('has-text'); }
    function you(text) {
      resetComposer();
      comp.classList.add('is-sent');
      setTimeout(function () { comp.classList.remove('is-sent'); }, 240);
      var b = make('div', 'hm-c-me'); b.textContent = text; return b;
    }
    function turnRow(tool, isDone) {
      var row = make('div', 'hm-c-turn' + (isDone ? ' is-done' : ''), '<span class="hm-c-st"></span><span class="hm-c-steps"><code></code></span>');
      row.querySelector('.hm-c-st').textContent = isDone ? 'Done' : 'Working\u2026';
      row.querySelector('code').textContent = tool;
      return row;
    }
    // Hide the answer's words, then show them a few at a time, like the
    // server's message.delta pieces (about every 80 ms).
    function wrapWords(box) {
      var out = [], texts = [], walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
      while (walk.nextNode()) texts.push(walk.currentNode);
      $$('p,li,ul,ol', box).forEach(function (b) { b.classList.add('pend'); });
      texts.forEach(function (t) {
        var frag = document.createDocumentFragment();
        t.nodeValue.split(/(\s+)/).forEach(function (part) {
          if (!part) return;
          if (/^\s+$/.test(part)) { frag.appendChild(document.createTextNode(part)); return; }
          var s = make('span', 'w'); s.textContent = part; frag.appendChild(s); out.push(s);
        });
        t.parentNode.replaceChild(frag, t);
      });
      return out;
    }
    function show(word) {
      word.classList.add('on');
      for (var n = word.parentNode; n && n.classList && !n.classList.contains('hm-c-bot'); n = n.parentNode) n.classList.remove('pend');
    }

    async function type(text, tok) {
      comp.classList.add('has-text');
      for (var i = 1; i <= text.length; i++) {
        typed.textContent = text.slice(0, i);
        await wait(text.charAt(i - 1) === ' ' ? 60 : 26 + Math.random() * 36, tok);
      }
      await wait(460, tok);
    }
    async function tool(name, tags, tok) {
      var row = add(turnRow(name, false), true);
      line('tool.started', name);
      await wait(420, tok);
      row.classList.add('is-open'); down();
      await wait(950, tok);
      line('tool.done', 'ok \u00b7 ' + tags);
      row.classList.add('is-done');
      row.querySelector('.hm-c-st').textContent = 'Done';
      await wait(650, tok);
      row.classList.remove('is-open');
      await wait(300, tok);
    }
    async function ask(node, tok) {
      var card = add(node.firstElementChild.cloneNode(true), true);
      var t = node.getAttribute('data-tool');
      line('approval.requested', t + ' \u00b7 ' + node.getAttribute('data-risk'));
      await wait(320, tok);
      line('turn.waiting', 'paused for a yes');
      await wait(1900, tok);
      var yes = card.querySelector('.hm-c-pill.solid');
      if (yes) { yes.classList.add('is-tap'); await wait(220, tok); yes.classList.remove('is-tap'); }
      line('approval.resolved', 'yes');
      await wait(260, tok);
      card.classList.add('is-sent'); down();
      line('tool.started', t);
      await wait(650, tok);
      line('tool.done', 'ok \u00b7 sends \u00b7 ask');
      line('action.logged', node.getAttribute('data-log'));
      await wait(450, tok);
    }
    async function answer(html, tok) {
      var dots = add(make('div', 'hm-c-typing', '<i></i><i></i><i></i>'), true);
      await wait(700, tok);
      dots.remove();
      var box = make('div', 'hm-c-bot', html), words = wrapWords(box);
      add(box, true);
      pulse();
      for (var i = 0; i < words.length; i += 2) {
        show(words[i]);
        if (words[i + 1]) show(words[i + 1]);
        if (i % 6 === 0) down();
        await wait(80, tok);
      }
      down();
      line('message.done', '');
    }
    async function play(i, tok) {
      var steps = $$('[data-say]', scenes[i]);
      setPick(i, 0);
      for (var s = 0; s < steps.length; s++) {
        var st = steps[s], kind = st.getAttribute('data-say');
        if (kind === 'you') { await wait(550, tok); await type(st.textContent, tok); add(you(st.textContent), true); await wait(380, tok); }
        else if (kind === 'ev') { line(st.getAttribute('data-k'), st.textContent); await wait(280, tok); }
        else if (kind === 'tool') await tool(st.getAttribute('data-tool'), st.getAttribute('data-tags'), tok);
        else if (kind === 'ask') await ask(st, tok);
        else if (kind === 'bot') await answer(st.innerHTML, tok);
        setPick(i, (s + 1) / steps.length);
      }
      await wait(3400, tok);
    }
    async function clear(tok) {
      resetComposer();
      msgs.classList.add('is-clearing');
      await wait(400, tok);
      msgs.innerHTML = '';
      msgs.classList.remove('is-clearing');
      msgs.scrollTop = 0;
    }
    async function loop(start, first) {
      var tok = ++run, i = start;
      try {
        if (!first) await clear(tok);
        for (;;) {
          await play(i, tok);
          i = (i + 1) % scenes.length;
          await clear(tok);
        }
      } catch (e) { if (e !== STOP) throw e; }
    }
    // Reduced motion: a pick shows where that scene ends, at once.
    function finale(i) {
      run++;
      setPick(i, 1);
      resetComposer();
      msgs.innerHTML = '';
      $$('[data-say]', scenes[i]).forEach(function (st) {
        var kind = st.getAttribute('data-say');
        if (kind === 'you') add(you(st.textContent));
        else if (kind === 'ev') line(st.getAttribute('data-k'), st.textContent);
        else if (kind === 'tool') { add(turnRow(st.getAttribute('data-tool'), true)); line('tool.started', st.getAttribute('data-tool')); line('tool.done', 'ok \u00b7 ' + st.getAttribute('data-tags')); }
        else if (kind === 'ask') { var c = st.firstElementChild.cloneNode(true); c.classList.add('is-sent'); add(c); line('approval.resolved', 'yes'); line('action.logged', st.getAttribute('data-log')); }
        else if (kind === 'bot') { add(make('div', 'hm-c-bot', st.innerHTML)); line('message.done', ''); }
      });
      msgs.scrollTop = msgs.scrollHeight;
    }
    // A pick tells screen readers what that chat says; the phone itself is hidden from them.
    var said = $('[data-chat-status]', stage);
    function tell(i) {
      if (!said) return;
      var parts = [];
      $$('[data-say="you"],[data-say="bot"]', scenes[i]).forEach(function (st) {
        parts.push((st.getAttribute('data-say') === 'you' ? 'You: ' : 'Assistant: ') + st.textContent.replace(/\s+/g, ' ').trim());
      });
      said.textContent = '';
      setTimeout(function () { said.textContent = 'Sample chat. ' + parts.join(' '); }, 120);
    }
    picks.forEach(function (b, j) {
      b.addEventListener('click', function () { tell(j); if (calm()) finale(j); else loop(j, false); });
    });
    if (calm()) return;
    // The phone is hidden while it rises in, so the first chat can start from empty at once.
    msgs.innerHTML = '';
    loop(0, true);
  }

  // ---- The approval card in "Asks first": try Send, Edit and No.
  function approvals() {
    var card = $('[data-apr]');
    if (!card) return;
    var status = $('[data-apr-status]', card), subject = $('[data-apr-subject]', card), body = $('[data-apr-body]', card);
    var log = $('[data-actlog]'), btns = $$('[data-apr-act]', card);
    var first = { s: subject.textContent, b: body.textContent }, edited = false;
    // After an answer only "Start again" is left, and focus moves to it so it is not lost.
    function mode(final) {
      var had = card.contains(document.activeElement);
      btns.forEach(function (b) { b.hidden = (b.getAttribute('data-apr-act') === 'reset') !== final; });
      var to = card.querySelector(final ? '[data-apr-act="reset"]' : '[data-apr-act="yes"]');
      if (had && to) to.focus();
    }
    function now() { var d = new Date(), h = d.getHours(), m = d.getMinutes(); return (h < 10 ? '0' : '') + h + ':' + (m < 10 ? '0' : '') + m; }
    card.addEventListener('click', function (e) {
      var b = e.target.closest('[data-apr-act]');
      if (!b) return;
      var act = b.getAttribute('data-apr-act');
      if (act === 'yes') {
        card.classList.remove('is-no');
        card.classList.add('is-sent');
        status.textContent = 'Sent to Sam, and written to the action log.';
        if (log) {
          var li = make('li', calm() ? '' : 'is-new', '<time></time><code>email.send</code><span></span><em class="none">No undo</em>');
          li.children[0].textContent = now();
          li.children[2].textContent = 'Sent \u201c' + subject.textContent + '\u201d to Sam';
          log.appendChild(li);
          while (log.children.length > 4) log.removeChild(log.firstChild);
        }
        mode(true);
      } else if (act === 'no') {
        card.classList.add('is-no');
        status.textContent = 'Not sent. The assistant is told you said no.';
        mode(true);
      } else if (act === 'edit') {
        edited = !edited;
        subject.textContent = edited ? 'Running 15 minutes late' : first.s;
        body.textContent = edited ? 'Hi Sam, I\u2019m running about 15 minutes late. Start without me.' : first.b;
        subject.classList.toggle('is-changed', edited);
        body.classList.toggle('is-changed', edited);
        if (!calm()) { card.classList.remove('is-redo'); card.getBoundingClientRect(); card.classList.add('is-redo'); }
        status.textContent = edited ? 'You changed the mail, so the Safety Gate checks it again. Your yes is for this version only.' : 'Back to the first version.';
      } else if (act === 'reset') {
        card.classList.remove('is-sent', 'is-no');
        status.textContent = '';
        mode(false);
      }
    });
  }

  // ---- The tool rows: pause button, and no work while off screen.
  function marquee() {
    var mq = $('[data-mq]'), btn = $('[data-mq-toggle]');
    if (!mq) return;
    whenSeen(mq, function (on) { mq.classList.toggle('is-off', !on); });
    if (btn) btn.addEventListener('click', function () {
      var p = !mq.classList.contains('is-paused');
      mq.classList.toggle('is-paused', p);
      btn.setAttribute('aria-pressed', p ? 'true' : 'false');
      btn.textContent = p ? 'Play' : 'Pause';
    });
  }

  // ---- The app screens: previous and next buttons.
  function gallery() {
    var gal = $('.hm-gallery');
    if (!gal) return;
    var prev = $('[data-gal="-1"]'), next = $('[data-gal="1"]');
    function update() {
      var max = gal.scrollWidth - gal.clientWidth - 2;
      if (prev) prev.disabled = gal.scrollLeft <= 2;
      if (next) next.disabled = gal.scrollLeft >= max;
    }
    function go(dir) {
      var item = $('.hm-gal-item', gal), gap = parseFloat(getComputedStyle(gal).columnGap) || 24;
      var w = item ? item.getBoundingClientRect().width + gap : 300;
      gal.scrollBy({ left: dir * w * Math.max(1, Math.floor(gal.clientWidth / w) - 1), behavior: calm() ? 'auto' : 'smooth' });
    }
    if (prev) prev.addEventListener('click', function () { go(-1); });
    if (next) next.addEventListener('click', function () { go(1); });
    gal.addEventListener('scroll', function () { requestAnimationFrame(update); }, { passive: true });
    addEventListener('resize', update);
    update();
  }
})();
