//! CSS and JS shipped as static assets. No outside scripts, fonts or CSS:
//! Inter is bundled (woff2), Lucide icons are bundled (inline SVG).

pub const TOKENS_CSS: &str = r#"@font-face{font-family:Inter;font-style:normal;font-weight:400;font-display:swap;src:url("fonts/inter-latin-400.woff2") format("woff2")}
@font-face{font-family:Inter;font-style:normal;font-weight:500;font-display:swap;src:url("fonts/inter-latin-500.woff2") format("woff2")}
@font-face{font-family:Inter;font-style:normal;font-weight:600;font-display:swap;src:url("fonts/inter-latin-600.woff2") format("woff2")}
@font-face{font-family:Inter;font-style:normal;font-weight:700;font-display:swap;src:url("fonts/inter-latin-700.woff2") format("woff2")}

:root{
  --font-sans:Inter,ui-sans-serif,system-ui,-apple-system,sans-serif;
  --font-mono:ui-monospace,Menlo,monospace;
  --page:#FAFAFA;--card:#FFFFFF;--raised:#FFFFFF;--field:#F1F1F1;--bubble:#EDEDED;
  --code:#F4F4F4;--line:#E4E4E4;--scrim:rgba(10,10,10,.32);
  --text:#0A0A0A;--mute:#666666;--ink:#0A0A0A;--on-ink:#FFFFFF;
  --accent:#0A0A0A;--on-accent:#FFFFFF;--accent-soft:#0A0A0A0F;
  --ok:#157A42;--warn:#8A5D00;--bad:#B8291F;--on-ok:#FFFFFF;--on-warn:#FFFFFF;--on-bad:#FFFFFF;
  --shadow:0 0 0 1px #E4E4E4;
  --shadow-raised:0 0 0 1px #E4E4E4,0 12px 32px rgba(0,0,0,.08);
  --space-1:2px;--space-2:4px;--space-3:6px;--space-4:8px;--space-5:12px;--space-6:16px;--space-7:20px;--space-8:24px;--space-9:32px;--space-10:48px;
  --radius-xs:6px;--radius-sm:10px;--radius-md:14px;--radius-lg:20px;--radius-xl:22px;--radius-2xl:30px;--radius-full:999px;
  --touch-min:44px;--control-h:40px;--row-h:52px;--read-max:680px;
  --icon-xs:16px;--icon-sm:20px;--icon-md:22px;--icon-lg:28px;--icon-stroke:1.9;--icon-stroke-active:2.4;
  --fs-display:2.125rem;--lh-display:37px;--fs-title:1.375rem;--lh-title:28px;--fs-headline:1.0625rem;--lh-headline:24px;
  --fs-body:1rem;--lh-body:1.45;--fs-small:.875rem;--lh-small:1.4;--fs-caption:.8125rem;--lh-caption:1.35;
  --fs-mono:.8125rem;--lh-mono:1.5;--fs-number:2.75rem;--lh-number:48px;
  --fw-400:400;--fw-500:500;--fw-600:600;--fw-700:700;
  --dur-instant:80ms;--dur-quick:150ms;--dur-base:240ms;--dur-slow:320ms;--dur-page:420ms;
  --ease-out:cubic-bezier(.2,.8,.2,1);--ease-in:cubic-bezier(.4,0,1,1);--ease-in-out:cubic-bezier(.7,0,.2,1);--ease-spring:cubic-bezier(.3,1.6,.5,1);
  --bp-medium:600px;--bp-expanded:840px;--bp-large:1200px;
  color-scheme:light;
}
:root[data-theme="dark"]{
  --page:#000000;--card:#111111;--raised:#1A1A1A;--field:#1A1A1A;--bubble:#1C1C1C;--code:#0A0A0A;--line:#262626;--scrim:rgba(0,0,0,.56);
  --text:#EDEDED;--mute:#8F8F8F;--ink:#EDEDED;--on-ink:#0A0A0A;
  --accent:#EDEDED;--on-accent:#0A0A0A;--accent-soft:#EDEDED1A;
  --ok:#43C076;--warn:#E2A826;--bad:#FF6B63;--on-ok:#04210F;--on-warn:#2A1A00;--on-bad:#2A0A08;
  --shadow:none;--shadow-raised:0 0 0 1px #262626;color-scheme:dark;
}
@media (prefers-color-scheme: dark){
  :root:not([data-theme="light"]):not([data-theme="dark"]){
    --page:#000000;--card:#111111;--raised:#1A1A1A;--field:#1A1A1A;--bubble:#1C1C1C;--code:#0A0A0A;--line:#262626;--scrim:rgba(0,0,0,.56);
    --text:#EDEDED;--mute:#8F8F8F;--ink:#EDEDED;--on-ink:#0A0A0A;
    --accent:#EDEDED;--on-accent:#0A0A0A;--accent-soft:#EDEDED1A;
    --ok:#43C076;--warn:#E2A826;--bad:#FF6B63;--on-ok:#04210F;--on-warn:#2A1A00;--on-bad:#2A0A08;--shadow:none;--shadow-raised:0 0 0 1px #262626;color-scheme:dark;
  }
}
"#;

pub const MAIN_CSS: &str = r#"*{box-sizing:border-box}
html{scroll-behavior:smooth}
body{margin:0;background:var(--page);color:var(--text);font-family:var(--font-sans);font-size:var(--fs-body);line-height:var(--lh-body);-webkit-text-size-adjust:100%}
a{color:var(--accent);text-decoration:none}
a:hover{text-decoration:underline}
h1,h2,h3,h4,h5,h6{font-weight:var(--fw-600);line-height:1.25;color:var(--text)}
h1{font-size:var(--fs-display);line-height:var(--lh-display);font-weight:var(--fw-700);letter-spacing:-0.02em;margin:0 0 var(--space-6)}
h2{font-size:var(--fs-title);line-height:var(--lh-title);letter-spacing:-0.02em;margin:var(--space-9) 0 var(--space-5);padding-bottom:var(--space-3);border-bottom:1px solid var(--line)}
h3{font-size:var(--fs-headline);line-height:var(--lh-headline);margin:var(--space-7) 0 var(--space-4)}
h4{font-size:var(--fs-body);margin:var(--space-6) 0 var(--space-3)}
p{margin:0 0 var(--space-5)}
ul,ol{margin:0 0 var(--space-5);padding-left:1.4em}
li{margin:0 0 var(--space-2)}
code{font-family:var(--font-mono);font-size:.9286em;background:var(--code);padding:1px 5px;border-radius:var(--radius-xs)}
pre{background:var(--code);border-radius:var(--radius-md);padding:var(--space-6);overflow:auto}
p code,li code,td code{overflow-wrap:anywhere}
pre code{background:none;padding:0;font-size:var(--fs-mono);line-height:var(--lh-mono)}
hr{border:0;border-top:1px solid var(--line);margin:var(--space-8) 0}
blockquote{margin:0 0 var(--space-5);padding:var(--space-3) var(--space-6);border-left:3px solid var(--line);color:var(--mute)}
table{border-collapse:collapse;width:100%;margin:0 0 var(--space-6);font-size:var(--fs-small);background:var(--card);border-radius:var(--radius-lg);overflow:hidden;box-shadow:var(--shadow)}
th,td{text-align:left;padding:var(--space-4) var(--space-5);border-bottom:1px solid var(--line);vertical-align:top}
th{font-weight:var(--fw-600);background:var(--field)}
tr:last-child td{border-bottom:0}
img{max-width:100%;height:auto}
.skip{position:absolute;left:-999px}
.sr-only{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);clip-path:inset(50%);white-space:nowrap}
:focus-visible{outline:2px solid var(--ink);outline-offset:2px}
h2,h3,h4{scroll-margin-top:72px}
.anchor{margin-left:var(--space-3);font-weight:var(--fw-400);color:var(--mute);text-decoration:none;opacity:0;transition:opacity var(--dur-quick) var(--ease-out)}
h2:hover .anchor,h3:hover .anchor,.anchor:focus-visible{opacity:1}
@media (hover:none){.anchor{opacity:.6}}
.tablewrap{overflow-x:auto;margin:0 0 var(--space-6)}
.tablewrap table{margin:0}
.prose pre{max-width:100%}
.rdesc{color:var(--mute);font-size:var(--fs-caption)}
.skip:focus{left:var(--space-6);top:var(--space-6);background:var(--card);padding:var(--space-3) var(--space-5);min-height:44px;display:inline-flex;align-items:center;border-radius:var(--radius-sm);z-index:50}

.layout{min-height:100vh}
.icon{display:inline-flex;align-items:center;justify-content:center;color:inherit}
.icon svg{width:var(--icon-md);height:var(--icon-md);stroke-width:var(--icon-stroke);flex:none}

/* header */
.topbar{position:sticky;top:0;z-index:20;display:none;align-items:center;gap:var(--space-4);padding:var(--space-4) var(--space-6);background:var(--card);border-bottom:1px solid var(--line)}
.topbar .menu-btn{display:inline-flex;align-items:center;gap:var(--space-2);min-height:var(--touch-min);padding:var(--space-2) var(--space-4);background:none;border:0;color:var(--text);border-radius:var(--radius-sm);font:inherit}
.topbar .menu-btn:hover{background:var(--field)}
.topbar .brand{font-weight:var(--fw-600);color:var(--text)}

/* sidebar */
.sidebar{position:fixed;top:0;left:0;bottom:0;width:288px;display:flex;flex-direction:column;background:var(--card);border-right:1px solid var(--line);overflow-y:auto;z-index:30}
.sidebar-head{display:flex;align-items:center;justify-content:space-between;padding:var(--space-6) var(--space-6) var(--space-4)}
.sidebar-head .brand{font-weight:var(--fw-700);font-size:var(--fs-headline);letter-spacing:-0.02em;color:var(--text)}
.iconbtn{display:inline-flex;align-items:center;justify-content:center;width:var(--touch-min);height:var(--touch-min);min-width:var(--touch-min);background:none;border:0;color:var(--text);border-radius:var(--radius-sm);cursor:pointer}
.iconbtn:hover{background:var(--field)}
.iconbtn:active{transform:scale(.98)}
.theme-btn .moon{display:none}
:root[data-theme="dark"] .theme-btn .sun{display:none}
:root[data-theme="dark"] .theme-btn .moon{display:inline-flex}
@media (prefers-color-scheme: dark){:root:not([data-theme="light"]):not([data-theme="dark"]) .theme-btn .sun{display:none}:root:not([data-theme="light"]):not([data-theme="dark"]) .theme-btn .moon{display:inline-flex}}
.demo-label{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute);display:block;margin:var(--space-2) 0}
.search{padding:0 var(--space-6) var(--space-4)}
.search input{width:100%;height:var(--control-h);padding:0 var(--space-5);background:var(--field);border:1px solid var(--line);border-radius:var(--radius-md);font:inherit;color:var(--text)}
.search input:focus{outline:2px solid var(--ink);outline-offset:2px}
#results{list-style:none;margin:var(--space-2) 0 0;padding:0}
#results li a{display:block;padding:var(--space-3) var(--space-5);color:var(--text);border-radius:var(--radius-sm)}
#results li a:hover{background:var(--field);text-decoration:none}
#results li a mark{background:var(--accent-soft);color:inherit;border-radius:2px}
#results:empty{display:none}
.nav{padding:0 var(--space-3) var(--space-8);flex:1}
.nav .section{margin:var(--space-5) 0 0;padding:0 var(--space-3)}
.nav .section > .stitle{display:block;font-size:var(--fs-caption);font-weight:var(--fw-600);letter-spacing:.01em;color:var(--mute);text-transform:uppercase;padding:0 var(--space-3) var(--space-2)}
.nav .section > .stitle a{color:var(--mute)}
.nav .section > .stitle a{display:inline-block;padding:4px 0;margin:-4px 0}
.nav .section > .stitle a:hover{color:var(--text);text-decoration:none}
.nav .pl{display:block;padding:var(--space-2) var(--space-3);border-radius:var(--radius-sm);color:var(--text);font-size:var(--fs-small)}
.nav .pl:hover{background:var(--field);text-decoration:none}
.nav .pl.active{background:var(--accent-soft);color:var(--accent);font-weight:var(--fw-600)}

/* main */
.main{margin-left:288px}
.main .prose{max-width:var(--read-max);margin:0 auto;padding:var(--space-9) var(--space-8) var(--space-10)}
.scrim{display:none}
.home-list{list-style:none;padding:0}
.home-list>li{margin:0 0 var(--space-7)}
.home-list h2{margin:0 0 var(--space-3);border:0;padding:0}
.home-list .sub{list-style:none;padding:0;margin:0}
.home-list .sub li{margin:0 0 var(--space-2)}

/* responsive */
@media (max-width:839px){
  .topbar{display:flex}
  .sidebar{transform:translateX(-100%);visibility:hidden;transition:transform var(--dur-slow) var(--ease-out),visibility 0s linear var(--dur-slow);box-shadow:var(--shadow-raised)}
  .sidebar.open{transform:translateX(0);visibility:visible;transition:transform var(--dur-slow) var(--ease-out),visibility 0s}
  .main{margin-left:0}
  .main .prose{padding:var(--space-6) var(--space-6) var(--space-10)}
  .scrim.show{display:block;position:fixed;inset:56px 0 0 0;background:var(--scrim);z-index:25}
}
@media (max-width:599px){
  h1{font-size:1.75rem;line-height:32px}
}

/* showcase */
.showcase{margin-top:var(--space-9);border-top:1px solid var(--line);padding-top:var(--space-8)}
.showcase h2.show-title{margin-top:0}
.swatch-row{display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:var(--space-4);margin:0 0 var(--space-6)}
.swatch{background:var(--card);border:1px solid var(--line);border-radius:var(--radius-lg);overflow:hidden;box-shadow:var(--shadow)}
.swatch .chip{height:64px}
.swatch .meta{padding:var(--space-3) var(--space-4)}
.swatch .meta .name{font-weight:var(--fw-600);font-size:var(--fs-small)}
.swatch .meta .val{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute)}
.dark-swatches{background:var(--page)}
.type-scale .row{display:flex;align-items:baseline;gap:var(--space-6);padding:var(--space-3) 0;border-bottom:1px solid var(--line)}
.type-scale .row .lbl{width:120px;flex:none;font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute)}
.space-bar{height:var(--space-6);background:var(--accent-soft);border-radius:var(--radius-xs);margin:var(--space-2) 0}
.demo-row{display:flex;flex-wrap:wrap;gap:var(--space-4);align-items:center;margin:0 0 var(--space-6)}
.btn{display:inline-flex;align-items:center;gap:var(--space-2);min-height:var(--control-h);padding:0 var(--space-6);border-radius:var(--radius-full);font:inherit;font-weight:var(--fw-500);border:1px solid transparent;cursor:pointer;transition:transform var(--dur-instant) var(--ease-out),background var(--dur-quick) var(--ease-out)}
.btn:active{transform:scale(.98)}
.btn:disabled{opacity:.4;cursor:default}
.btn.primary{background:var(--ink);color:var(--on-ink)}
.btn.secondary{background:var(--field);color:var(--text);border-color:var(--line)}
.btn.ghost{background:none;color:var(--text)}
.btn.danger{background:none;color:var(--bad)}
.btn.danger.solid{background:var(--bad);color:var(--on-bad)}
.btn.icon{width:var(--touch-min);height:var(--touch-min);padding:0;justify-content:center;border-radius:var(--radius-full)}
.bubbles{display:flex;flex-direction:column;gap:var(--space-7);max-width:420px;margin:0 0 var(--space-6)}
.bubble{max-width:82%;padding:var(--space-4) var(--space-5);border-radius:var(--radius-lg)}
.bubble.me{align-self:flex-end;background:var(--ink);color:var(--on-ink);border-bottom-right-radius:var(--radius-xs)}
.bubble.bot{align-self:flex-start;background:var(--bubble);color:var(--text);border-bottom-left-radius:var(--radius-xs);max-width:88%}
.card{background:var(--card);border-radius:var(--radius-xl);padding:var(--space-6);box-shadow:var(--shadow);border:1px solid var(--line);max-width:420px;margin:0 0 var(--space-6)}
.card h3{margin:0 0 var(--space-2)}
.toast{position:fixed;left:50%;transform:translateX(-50%);bottom:var(--space-8);background:var(--ink);color:var(--on-ink);padding:var(--space-4) var(--space-6);border-radius:var(--radius-full);box-shadow:var(--shadow-raised);opacity:0;pointer-events:none;transition:opacity var(--dur-quick) var(--ease-out),transform var(--dur-base) var(--ease-spring)}
.toast.show{opacity:1;transform:translateX(-50%) translateY(-4px)}
.sheet-demo{position:relative;height:0;overflow:hidden}
.sheet-panel{position:fixed;left:50%;bottom:0;transform:translateX(-50%) translateY(100%);width:min(420px,90vw);background:var(--raised);border-radius:var(--radius-2xl) var(--radius-2xl) 0 0;box-shadow:var(--shadow-raised);padding:var(--space-8) var(--space-6) var(--space-10);z-index:40;visibility:hidden;transition:transform var(--dur-slow) var(--ease-out),visibility 0s linear var(--dur-slow)}
.sheet-panel.open{transform:translateX(-50%) translateY(0);visibility:visible}
.sheet-scrim{position:fixed;inset:0;background:var(--scrim);opacity:0;pointer-events:none;transition:opacity var(--dur-base) var(--ease-out);z-index:35}
.sheet-scrim.open{opacity:1;pointer-events:auto}
.icon-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:var(--space-4);margin:0 0 var(--space-6)}
.icon-cell{display:flex;flex-direction:column;align-items:center;gap:var(--space-2);padding:var(--space-5) var(--space-3);background:var(--card);border:1px solid var(--line);border-radius:var(--radius-lg)}
.icon-cell .icon svg{width:var(--icon-lg);height:var(--icon-lg)}
.icon-cell .name{font-size:var(--fs-caption);color:var(--mute)}
.radius-sample{width:72px;height:72px;background:var(--accent-soft);border:1px solid var(--line);margin:0 0 var(--space-2)}
.radius-row{display:flex;flex-wrap:wrap;gap:var(--space-6);align-items:flex-end;margin:0 0 var(--space-6)}
.radius-row figure{margin:0;text-align:center}
.radius-row figcaption{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute)}
.motion-card{background:var(--card);border:1px solid var(--line);border-radius:var(--radius-lg);padding:var(--space-6);margin:0 0 var(--space-6)}
.motion-stage{height:80px;position:relative;background:var(--field);border-radius:var(--radius-md);overflow:hidden;margin-top:var(--space-4)}
.motion-stage .mover{position:absolute;top:50%;left:0;width:24px;height:24px;border-radius:var(--radius-full);background:var(--accent);transform:translateY(-50%)}
/* roadmap visual */
.roadmap .rm-timeline{position:relative;display:flex;overflow-x:auto;padding:var(--space-6) 0 var(--space-4);gap:var(--space-1)}
.roadmap .rm-line{position:absolute;top:calc(var(--space-6) + 18px);left:60px;right:60px;height:2px;background:var(--ok)}
.roadmap .rm-node{flex:0 0 auto;min-width:76px;display:flex;flex-direction:column;align-items:center;text-align:center;position:relative;z-index:1;padding:0 var(--space-2)}
.roadmap .rm-dot{width:36px;height:36px;border-radius:var(--radius-full);display:flex;align-items:center;justify-content:center;margin-bottom:var(--space-3);background:var(--card);border:1px solid var(--line)}
.roadmap .rm-dot svg{width:18px;height:18px}
.roadmap .rm-done .rm-dot{background:var(--ok);color:var(--on-ok);border-color:var(--ok)}
.roadmap .rm-step{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute)}
.roadmap .rm-label{font-size:var(--fs-small);line-height:var(--lh-small);max-width:72px}
.roadmap .rm-pills{display:flex;flex-wrap:wrap;gap:var(--space-2);margin:0 0 var(--space-5)}
.roadmap .rm-pill{background:var(--accent-soft);color:var(--accent);border-radius:var(--radius-full);padding:var(--space-2) var(--space-4);font-size:var(--fs-caption);font-weight:var(--fw-500)}
.roadmap .rm-next{display:grid;grid-template-columns:repeat(auto-fill,minmax(180px,1fr));gap:var(--space-4);margin:0 0 var(--space-5)}
.roadmap .rm-milestone{border:1px dashed var(--line);border-radius:var(--radius-lg);padding:var(--space-5)}
.roadmap .rm-milestone .rm-dot{width:32px;height:32px;background:transparent;border:1px dashed var(--mute);color:var(--mute);margin-bottom:var(--space-3)}
.roadmap .rm-pending{color:var(--mute)}
.roadmap .rm-mtitle{font-weight:var(--fw-600)}
.roadmap .rm-msub{font-size:var(--fs-caption);color:var(--mute);margin-top:var(--space-1)}
.roadmap .rm-legend{display:flex;gap:var(--space-5);flex-wrap:wrap;margin:0 0 var(--space-5)}
.roadmap .rm-li{display:inline-flex;align-items:center;gap:var(--space-2);font-size:var(--fs-caption);color:var(--mute)}
.roadmap .rm-li svg{width:16px;height:16px}
.roadmap .rm-decisions{list-style:none;padding:0;margin:0 0 var(--space-5);display:grid;gap:var(--space-2)}
.roadmap .rm-dec{display:flex;align-items:center;gap:var(--space-3);padding:var(--space-3) var(--space-4);background:var(--card);border:1px solid var(--line);border-radius:var(--radius-md)}
.roadmap .rm-ico{flex:none;display:inline-flex}
.roadmap .rm-ico svg{width:18px;height:18px}
.roadmap .rm-dec.rm-decided .rm-ico{color:var(--ok)}
.roadmap .rm-dec.rm-proposed .rm-ico{color:var(--accent)}
.roadmap .rm-dec.rm-open .rm-ico{color:var(--warn)}
.roadmap .rm-q{flex:1;font-size:var(--fs-small)}
.roadmap .rm-tag{font-size:var(--fs-caption);font-weight:var(--fw-500);color:var(--mute)}
.roadmap .rm-overview{display:grid;grid-template-columns:repeat(auto-fill,minmax(180px,1fr));gap:var(--space-4);margin:0 0 var(--space-5)}
.roadmap .rm-phase{display:flex;flex-direction:column;gap:var(--space-2);padding:var(--space-6);border-radius:var(--radius-lg);border:1px solid var(--line);background:var(--card);color:var(--text);text-decoration:none}
.roadmap .rm-phase:hover{text-decoration:none;border-color:var(--accent)}
.roadmap .rm-pico{width:36px;height:36px;border-radius:var(--radius-full);display:inline-flex;align-items:center;justify-content:center;background:var(--field)}
.roadmap .rm-pico svg{width:18px;height:18px}
.roadmap .rm-phase.rm-done .rm-pico{background:var(--ok);color:var(--on-ok)}
.roadmap .rm-phase.rm-next .rm-pico{color:var(--accent)}
.roadmap .rm-phase.rm-open .rm-pico{color:var(--warn)}
.roadmap .rm-ptitle{font-weight:var(--fw-600);font-size:var(--fs-body)}
.roadmap .rm-psub{font-size:var(--fs-caption);color:var(--mute)}

/* roadmap board: the Roadmap home page */
.prose:has(.rm-board){max-width:1180px}
.rm-board{display:flex;flex-direction:column;gap:var(--space-8)}
.rm-hero{background:linear-gradient(135deg,var(--accent-soft),var(--card));border:1px solid var(--line);border-radius:var(--radius-2xl);padding:var(--space-8);display:flex;flex-direction:column;gap:var(--space-5)}
.rm-kicker{margin:0;font-family:var(--font-mono);font-size:var(--fs-caption);letter-spacing:.08em;text-transform:uppercase;color:var(--accent)}
.rm-h1{margin:0;font-size:var(--fs-display);line-height:var(--lh-display);font-weight:var(--fw-700);max-width:22ch}
.rm-stats{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:var(--space-3)}
.rm-stat{display:flex;flex-direction:column;gap:var(--space-1);padding:var(--space-4) var(--space-5);background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:var(--radius-lg);text-decoration:none;transition:transform var(--dur-quick) var(--ease-out),border-color var(--dur-quick) var(--ease-out)}
.rm-stat:hover{text-decoration:none;transform:translateY(-2px);border-color:var(--accent)}
.rm-num{font-size:var(--fs-headline);line-height:1.1;font-weight:var(--fw-700);font-variant-numeric:tabular-nums}
.rm-cap{font-size:var(--fs-caption);color:var(--mute)}
.rm-s-done .rm-num{color:var(--ok)}.rm-s-next .rm-num{color:var(--accent)}.rm-s-open .rm-num{color:var(--warn)}
.rm-progress{height:8px;border-radius:var(--radius-full);background:var(--field);overflow:hidden}
.rm-progress span{display:block;height:100%;border-radius:inherit;background:var(--ok);transform-origin:left;animation:rmGrow var(--dur-page) var(--ease-out) both}
@keyframes rmGrow{from{transform:scaleX(0)}to{transform:scaleX(1)}}

/* the winding road */
.rm-journey{position:relative;margin:var(--space-4) 0}
.rm-svg{position:absolute;inset:0;width:100%;height:100%;overflow:visible}
.rm-narrow{display:none}
.rm-surface{fill:none;stroke:var(--field);stroke-width:30px;stroke-linecap:round}
.rm-ahead{fill:none;stroke:var(--mute);stroke-width:3px;stroke-dasharray:2 9;stroke-linecap:round;opacity:.65}
.rm-travelled{fill:none;stroke:var(--ok);stroke-width:5px;stroke-linecap:round;stroke-dasharray:1;stroke-dashoffset:1;animation:rmDraw 1.6s var(--ease-out) .2s forwards}
@keyframes rmDraw{to{stroke-dashoffset:0}}
.rm-stops{list-style:none;margin:0;padding:0}
.rm-at{position:absolute;left:0;right:0;height:0;margin:0;padding:0;opacity:0;animation:rmIn var(--dur-slow) var(--ease-out) forwards;animation-delay:calc(var(--d) * 45ms)}
@keyframes rmIn{from{opacity:0;transform:translateY(8px)}to{opacity:1;transform:none}}
.rm-pin{position:absolute;left:var(--xw);top:0;transform:translate(-50%,-50%);z-index:2;width:40px;height:40px;border-radius:var(--radius-full);display:flex;align-items:center;justify-content:center;background:var(--card);border:2px dashed var(--accent);color:var(--accent);font-weight:var(--fw-700);font-size:var(--fs-small);box-shadow:var(--shadow)}
.rm-pin svg{width:18px;height:18px}
.rm-k-done .rm-pin{background:var(--ok);border:2px solid var(--ok);color:var(--on-ok)}
.rm-k-later .rm-pin{border-color:var(--warn);color:var(--warn)}
.rm-k-now .rm-pin{width:54px;height:54px;border:3px solid var(--accent);background:var(--accent-soft)}
.rm-pulse{width:16px;height:16px;border-radius:var(--radius-full);background:var(--accent);animation:rmPulse 2s var(--ease-out) infinite}
@keyframes rmPulse{0%{box-shadow:0 0 0 0 var(--accent)}70%{box-shadow:0 0 0 16px transparent}100%{box-shadow:0 0 0 0 transparent}}
.rm-card{position:absolute;top:0;transform:translateY(-50%);display:flex;flex-direction:column;gap:2px;width:min(320px,calc(var(--xw) - 52px));padding:var(--space-3) var(--space-4);background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:var(--radius-lg);box-shadow:var(--shadow);transition:transform var(--dur-quick) var(--ease-out),border-color var(--dur-quick) var(--ease-out)}
.rm-left .rm-card{right:calc(100% - var(--xw) + 34px);text-align:right}
.rm-right .rm-card{left:calc(var(--xw) + 34px);width:min(320px,calc(100% - var(--xw) - 52px))}
.rm-at:hover .rm-card{border-color:var(--accent);transform:translateY(calc(-50% - 2px))}
.rm-k-done .rm-card{border-color:color-mix(in srgb,var(--ok) 35%,var(--line))}
.rm-k-now .rm-card{border:2px solid var(--accent);background:var(--accent-soft)}
.rm-k-later .rm-card{border-style:dashed}
.rm-tag{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute);text-transform:uppercase;letter-spacing:.04em}
.rm-k-done .rm-tag{color:var(--ok)}.rm-k-now .rm-tag{color:var(--accent);font-weight:var(--fw-600)}.rm-k-next .rm-tag{color:var(--accent)}.rm-k-later .rm-tag{color:var(--warn)}
.rm-ct{font-weight:var(--fw-600);font-size:var(--fs-small);line-height:var(--lh-small)}
.rm-cd{font-size:var(--fs-caption);line-height:var(--lh-caption);color:var(--mute)}
@media (max-width:720px){
  .rm-wide{display:none}.rm-narrow{display:block}
  .rm-pin{left:var(--xn)}
  .rm-left .rm-card,.rm-right .rm-card{left:calc(23% + 30px);right:0;width:auto;text-align:left}
  .rm-surface{stroke-width:22px}
  .rm-cd{display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden}
}

/* choices to make */
.rm-decide h2,.rm-notes h2{display:flex;align-items:center;gap:var(--space-3)}
.rm-lc{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute);background:var(--field);border-radius:var(--radius-full);padding:0 var(--space-3)}
.rm-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:var(--space-3)}
.rm-q{display:flex;flex-direction:column;gap:var(--space-2);padding:var(--space-4);background:var(--card);color:var(--text);border:1px solid var(--line);border-left:3px solid var(--warn);border-radius:var(--radius-md)}
.rm-q .rm-tagc{align-self:flex-start}
.rm-cm{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute)}
.rm-more .rm-ct{color:var(--mute)}
.rm-tagc{display:inline-block;padding:0 var(--space-2);border-radius:var(--radius-full);font-size:var(--fs-caption);font-weight:var(--fw-500)}
.rm-t-open{background:var(--warn);color:var(--on-warn)}
.rm-t-proposed{background:var(--accent-soft);color:var(--accent)}
.rm-notes .rm-details{margin-top:var(--space-3)}

/* roadmap sub-pages: visual first, notes folded */
.rm-details{margin-top:var(--space-8);border:1px solid var(--line);border-radius:var(--radius-lg);padding:var(--space-4) var(--space-5);background:var(--card)}
.rm-details>summary{display:flex;align-items:center;gap:6px;min-height:44px;cursor:pointer;font-weight:var(--fw-600);color:var(--accent);list-style:none}
.rm-details>summary::-webkit-details-marker{display:none}
.rm-details>summary::before{content:"+"}
.rm-details[open]>summary::before{content:"−"}
.rm-details[open]>summary{margin-bottom:var(--space-4)}
.showcase.roadmap:first-of-type{margin-top:var(--space-5);border-top:0;padding-top:0}

/* haptics showcase */
.hap-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:var(--space-3);margin:var(--space-4) 0}
.hap-pad{display:flex;flex-direction:column;align-items:flex-start;gap:var(--space-1);padding:var(--space-5) var(--space-4);min-height:var(--touch-min);background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:var(--radius-lg);font:inherit;text-align:left;cursor:pointer;transition:border-color var(--dur-quick) var(--ease-out)}
.hap-pad:hover{border-color:var(--accent)}
.hap-pad:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.hap-dot{width:18px;height:18px;border-radius:var(--radius-full);background:var(--accent);margin-bottom:var(--space-2)}
.hap-reject .hap-dot{background:var(--bad)}.hap-confirm .hap-dot{background:var(--ok)}.hap-heavy .hap-dot{background:var(--ink)}.hap-attention .hap-dot{background:var(--warn)}
.hap-name{font-family:var(--font-mono);font-size:var(--fs-caption);font-weight:var(--fw-600)}
.hap-use{font-size:var(--fs-caption);color:var(--mute)}
.hap-pad.buzz{animation:hapShake 180ms var(--ease-out)}
.hap-tick.buzz{animation-duration:90ms}
.hap-confirm.buzz,.hap-reject.buzz{animation:hapShake 120ms var(--ease-out) 2}
.hap-heavy.buzz{animation:hapThud 220ms var(--ease-out)}
.hap-attention.buzz .hap-dot{animation:hapRise 360ms var(--ease-out)}
@keyframes hapShake{0%,100%{transform:none}25%{transform:translateX(-2px)}75%{transform:translateX(2px)}}
@keyframes hapThud{0%,100%{transform:none}40%{transform:scale(.96)}}
@keyframes hapRise{from{transform:scale(.4);opacity:.4}to{transform:none;opacity:1}}

/* ---------- home page ---------- */
body.hm{background:var(--page);color:var(--text)}
.hm main{max-width:1120px;margin:0 auto;padding:0 var(--space-8) var(--space-10);counter-reset:sec}
.hm a{color:var(--text)}
.hm-nav{position:sticky;top:0;z-index:20;display:flex;align-items:center;gap:var(--space-9);padding:0 var(--space-7);height:56px;background:var(--page);border-bottom:1px solid var(--line)}
.hm-logo{display:inline-flex;align-items:center;gap:10px;font-weight:var(--fw-600);font-size:0.9375rem;color:var(--text);text-decoration:none;letter-spacing:-.01em}
.hm-logo:hover{text-decoration:none}
.hm-logo{min-height:var(--touch-min)}
.hm-mark{width:14px;height:14px;border-radius:50%;background:var(--text)}
.hm-nav nav{display:flex;align-items:center;gap:var(--space-7);flex:1}
.hm-nav nav a{display:inline-flex;align-items:center;gap:6px;min-height:var(--touch-min);color:var(--mute);text-decoration:none;font-weight:var(--fw-500);font-size:0.875rem;transition:color var(--dur-quick) var(--ease-out)}
.hm-nav nav a svg{width:18px;height:18px}
.hm-nav nav a.gh{margin-left:auto;width:var(--touch-min);justify-content:center;color:var(--mute)}
.hm-nav nav a.gh span{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}
.hm-nav nav a:hover{color:var(--text);text-decoration:none}
.hm-nav nav a[aria-current="page"]{color:var(--text)}
.hm-nav .theme-btn{flex:none;width:var(--touch-min);height:var(--touch-min);min-width:var(--touch-min);color:var(--mute);margin-left:calc(var(--space-9) * -1 + var(--space-2))}
.hm-nav .theme-btn:hover{color:var(--text);background:none}
@media (max-width:560px){.hm-nav{gap:var(--space-4);padding:0 var(--space-4)}.hm-nav nav{gap:var(--space-4)}.hm-nav .theme-btn{margin-left:0}.hm-nav nav a{min-width:var(--touch-min);justify-content:center}}
@media (max-width:420px){.hm-nav nav a[href$="index.html"]:not(.hm-logo){display:none}}

/* Hero */
.hm-hero{display:grid;grid-template-columns:minmax(0,1fr) 280px;gap:var(--space-10);align-items:center;padding:88px 0 80px}
@media (max-width:860px){.hm-hero{grid-template-columns:1fr;padding:48px 0 56px;gap:var(--space-9)}}
.hm-kicker{margin:var(--space-6) 0 0;font-size:0.8125rem;color:var(--mute)}
.hm-hero h1{margin:0;max-width:16ch;font-size:clamp(2.125rem,4.6vw,3.25rem);line-height:1.08;letter-spacing:-.03em;font-weight:var(--fw-600)}
.hm-lede{color:var(--mute);font-size:var(--fs-body);line-height:1.6;max-width:52ch}
.hm-hero .hm-lede{font-size:1.125rem;margin:var(--space-7) 0 var(--space-8)}
.hm-ctas{display:flex;flex-wrap:wrap;gap:var(--space-4)}
.hm-btn{display:inline-flex;align-items:center;min-height:var(--touch-min);padding:0 var(--space-7);border-radius:var(--radius-sm);font-weight:var(--fw-500);font-size:0.9375rem;text-decoration:none;border:1px solid var(--text)}
.hm-btn:hover{text-decoration:none}
.hm-primary{background:var(--text);color:var(--page) !important}
.hm-primary:hover{opacity:.85}
.hm-secondary{background:transparent;color:var(--text);border-color:var(--line)}
.hm-secondary:hover{border-color:var(--text)}
.hm-hero-art{display:flex;justify-content:flex-end}
.hm-hero-art .hm-shot{width:280px}
@media (max-width:860px){.hm-hero-art{justify-content:flex-start}.hm-hero-art .hm-shot{width:240px}}

/* Sections */
.hm-sec{padding:var(--space-9) 0 80px;border-top:1px solid var(--line)}
.hm-sec h2{display:block;margin:0 0 var(--space-8);padding:0;border:0;font-size:clamp(1.5rem,2.6vw,1.875rem);letter-spacing:-.02em;font-weight:var(--fw-600)}
.hm-note{margin:var(--space-6) 0 0;color:var(--mute);font-size:0.8125rem}

/* What it does */
.hm-list{margin:0;padding-left:1.2em;max-width:62ch;font-size:1.0625rem;line-height:1.6}
.hm-list li{margin:0 0 var(--space-3)}
.hm-list li::marker{color:var(--mute)}

/* Screens: real screenshots in a plain rounded frame. */
.hm-screens{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:var(--space-8)}
@media (max-width:860px){.hm-screens{grid-template-columns:none;grid-auto-flow:column;grid-auto-columns:220px;overflow-x:auto;scroll-snap-type:x mandatory;padding-bottom:var(--space-4)}.hm-screens figure{scroll-snap-align:start}}
.hm-screens figure{margin:0;display:flex;flex-direction:column;gap:var(--space-4)}
.hm-screens figcaption{font-size:0.875rem;color:var(--mute)}
.hm-shot{border:1px solid var(--line);border-radius:28px;overflow:hidden;background:var(--page);line-height:0}
.hm-shot img,.real-shot img{width:100%;height:auto;display:block}
.for-dark{display:none !important}
:root[data-theme="dark"] .for-dark{display:block !important}
:root[data-theme="dark"] .for-light{display:none !important}
@media (prefers-color-scheme: dark){
  :root:not([data-theme="light"]) .for-dark{display:block !important}
  :root:not([data-theme="light"]) .for-light{display:none !important}
}
.real-shot{margin:0;width:240px;display:flex;flex-direction:column;gap:var(--space-3)}
.real-shot img{border:1px solid var(--line);border-radius:28px}

/* Run it yourself */
.hm-split{display:grid;grid-template-columns:.8fr 1.2fr;gap:var(--space-10);align-items:start}
@media (max-width:860px){.hm-split{grid-template-columns:1fr}}
.hm-split p a{text-decoration:underline;text-underline-offset:4px;text-decoration-color:var(--mute)}
.hm-split p a:hover{text-decoration-color:var(--text);text-decoration-thickness:2px}
.hm-code{margin:0;padding:var(--space-6) var(--space-7);background:var(--code);border:1px solid var(--line);border-radius:var(--radius-md);font-family:var(--font-mono);font-size:0.8125rem;line-height:1.7;overflow-x:auto;white-space:pre}
.hm-code code{background:none;padding:0;color:var(--text)}

/* Community: open columns on hairlines instead of boxes. */
.hm-community{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:var(--space-10) var(--space-10)}
@media (max-width:860px){.hm-community{grid-template-columns:1fr}}
.hm-panel{display:flex;flex-direction:column;gap:var(--space-5)}
.hm-panel h3{margin:0;padding-bottom:var(--space-4);border-bottom:1px solid var(--text);font-size:0.875rem;font-weight:var(--fw-600)}
.hm-empty{margin:0;color:var(--mute);font-size:var(--fs-small)}
.hm-more{margin-top:auto;font-size:0.875rem;color:var(--mute) !important}
.hm-more:hover{color:var(--text) !important;text-decoration:none}
.hm-leader{list-style:none;margin:0;padding:0;display:flex;flex-direction:column}
.hm-lrow{display:grid;grid-template-columns:28px minmax(0,1fr) auto;align-items:center;gap:var(--space-4);padding:var(--space-3) 0;border-bottom:1px solid var(--line)}
.hm-lrow img,.hm-av{width:28px;height:28px;border-radius:50%;background:var(--field);filter:grayscale(1)}
.hm-av{display:flex;align-items:center;justify-content:center;font-weight:600;font-size:0.8125rem}
.hm-lrow a{font-weight:var(--fw-500);font-size:0.875rem;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.hm-cnt{font-family:var(--font-mono);font-size:0.8125rem;color:var(--mute);white-space:nowrap}
.hm-log{list-style:none;margin:0;padding:0;display:flex;flex-direction:column}
.hm-log>li{display:flex;flex-direction:column;gap:3px;padding:var(--space-4) 0;border-bottom:1px solid var(--line)}
.hm-lt{display:flex;align-items:baseline;gap:var(--space-4);color:var(--text);font-weight:var(--fw-500);font-size:0.875rem}
.hm-lt:hover{text-decoration:underline;text-underline-offset:3px}
.hm-date{font-family:var(--font-mono);font-size:0.8125rem;color:var(--mute)}
.hm-tag{font-family:var(--font-mono);font-size:0.8125rem;color:var(--mute);flex:none}
.hm-notes{margin:var(--space-1) 0 0;padding-left:var(--space-6);color:var(--mute);font-size:0.8125rem}
.hm-state{font-family:var(--font-mono);font-size:0.8125rem;padding:0 6px;border-radius:4px;flex:none;border:1px solid var(--line);color:var(--mute)}
.hm-merged{background:var(--text);color:var(--page);border-color:var(--text)}
.hm-open{color:var(--text);border-color:var(--text)}
.hm-closed{text-decoration:line-through}
.hm-sha{font-size:0.8125rem;color:var(--mute);background:none;padding:0;flex:none}
.hm-fetched{color:var(--mute);font-size:0.8125rem;font-family:var(--font-mono);margin:var(--space-8) 0 0}
.hm-foot{display:flex;flex-wrap:wrap;align-items:center;gap:var(--space-7);max-width:1120px;margin:0 auto;padding:var(--space-8);border-top:1px solid var(--line);color:var(--mute);font-size:0.875rem}
.hm-foot span{font-weight:var(--fw-600);color:var(--text);margin-right:auto}
.hm-foot a{display:inline-flex;align-items:center;gap:var(--space-2);color:var(--mute)}
.hm-foot a:hover{color:var(--text);text-decoration:none}
.hm-foot svg{width:15px;height:15px}

/* design in action: phone frames, mock screen, adaptive states */
.demo-frame.light{--page:#FAFAFA;--card:#FFFFFF;--raised:#FFFFFF;--field:#F1F1F1;--bubble:#EDEDED;--code:#F4F4F4;--line:#E4E4E4;--scrim:rgba(10,10,10,.32);--text:#0A0A0A;--mute:#666666;--ink:#0A0A0A;--on-ink:#FFFFFF;--accent:#0A0A0A;--on-accent:#FFFFFF;--accent-soft:#0A0A0A0F;--ok:#157A42;--warn:#8A5D00;--bad:#B8291F;--on-ok:#FFFFFF;--on-warn:#FFFFFF;--on-bad:#FFFFFF;--shadow:0 0 0 1px #E4E4E4;--shadow-raised:0 0 0 1px #E4E4E4,0 12px 32px rgba(0,0,0,.08)}
.demo-frame.dark{--page:#000000;--card:#111111;--raised:#1A1A1A;--field:#1A1A1A;--bubble:#1C1C1C;--code:#0A0A0A;--line:#262626;--scrim:rgba(0,0,0,.56);--text:#EDEDED;--mute:#8F8F8F;--ink:#EDEDED;--on-ink:#0A0A0A;--accent:#EDEDED;--on-accent:#0A0A0A;--accent-soft:#EDEDED1A;--ok:#43C076;--warn:#E2A826;--bad:#FF6B63;--on-ok:#04210F;--on-warn:#2A1A00;--on-bad:#2A0A08;--shadow:none;--shadow-raised:0 0 0 1px #262626}
.phone-row{display:flex;gap:var(--space-8);flex-wrap:wrap;margin:0 0 var(--space-6)}
.demo-frame{margin:0}
.demo-frame .cap{font-family:var(--font-mono);font-size:var(--fs-caption);color:var(--mute);margin:0 0 var(--space-3)}
.phone{width:300px;background:var(--page);border:1px solid var(--line);border-radius:var(--radius-2xl);box-shadow:var(--shadow-raised);overflow:hidden;display:flex;flex-direction:column;height:560px}
.phone-chat{height:540px}
.ph-header{display:flex;align-items:center;justify-content:space-between;padding:var(--space-5);background:var(--card);border-bottom:1px solid var(--line)}
.ph-title{font-size:var(--fs-headline);font-weight:var(--fw-700);letter-spacing:-0.02em}
.ph-body{flex:1;overflow:auto;padding:var(--space-5);display:flex;flex-direction:column;gap:var(--space-4)}
.ph-body.chat-body{padding:var(--space-4)}
.ph-card{max-width:none;margin:0;box-shadow:none}
.ph-card.needs{display:flex;align-items:center;gap:var(--space-3)}
.ph-dot{width:9px;height:9px;border-radius:var(--radius-full);background:var(--bad);flex:none}
.ph-nav{display:flex;background:var(--card);border-top:1px solid var(--line)}
.demo-tab{flex:1;display:flex;flex-direction:column;align-items:center;gap:2px;padding:var(--space-3) 0;background:none;border:0;color:var(--mute);font:inherit;font-size:var(--fs-caption);cursor:pointer}
.demo-tab .icon svg{width:var(--icon-sm);height:var(--icon-sm)}
.demo-tab[aria-pressed="true"]{color:var(--accent)}
.demo-tab:hover{color:var(--text)}
.composer{display:flex;align-items:flex-end;gap:var(--space-3);padding:var(--space-3) var(--space-4);background:var(--card);border-top:1px solid var(--line)}
.composer textarea{flex:1;resize:none;border:1px solid var(--line);background:var(--field);border-radius:var(--radius-md);padding:var(--space-3) var(--space-4);font:inherit;color:var(--text);min-height:40px;max-height:120px}
.composer textarea:focus{outline:2px solid var(--ink);outline-offset:1px}
.turn{align-self:flex-start;background:var(--code);color:var(--mute);font-family:var(--font-mono);font-size:var(--fs-caption);padding:var(--space-2) var(--space-4);border-radius:var(--radius-md);max-width:88%;display:inline-flex;align-items:center;gap:var(--space-2)}
.turn .icon svg{width:14px;height:14px}
.turn .icon{color:var(--ok)}
.apr{background:var(--card);border:1px solid var(--line);border-radius:var(--radius-lg);padding:var(--space-4) var(--space-5);max-width:88%;align-self:flex-start;box-shadow:var(--shadow)}
.apr-q{font-weight:var(--fw-600);margin:0 0 var(--space-3)}
.apr-btns{display:flex;gap:var(--space-3)}
.chat-body .bubbles{margin:0;gap:var(--space-4)}
.swatch .meta .val{background:none;border:0;padding:0;text-align:left;cursor:pointer;min-height:44px;display:inline-flex;align-items:center}
.hm-more,.hm-foot a{min-height:44px;display:inline-flex;align-items:center}
@media (min-width:840px) and (pointer:fine){.swatch .meta .val,.hm-more,.hm-foot a{min-height:24px}}
/* Phone: 44px tap areas. Links in table cells, headings and roadmap text grow their hit area with padding and cancel it with margin, so the layout keeps its height. */
@media (max-width:839px){.btn{min-height:44px}.anchor{display:inline-block;min-width:44px;text-align:center;padding:14px 0;margin:-14px 0}td a{min-width:44px;text-align:center}.hm-foot a{min-width:44px;justify-content:center}td a,h2 a:not(.anchor),.stitle a,.rm-details p a{display:inline-block;padding:14px 0;margin:-14px 0}}
.swatch .meta .val:hover{color:var(--accent);text-decoration:underline}
.ui-state-btns{display:flex;flex-wrap:wrap;gap:var(--space-3);margin:0 0 var(--space-5)}
.smart-card{max-width:380px;margin:0 0 var(--space-5)}
.smart-card .ui-state{display:none}
.smart-card[data-state="loading"] .ui-loading,
.smart-card[data-state="empty"] .ui-empty,
.smart-card[data-state="error"] .ui-error,
.smart-card[data-state="success"] .ui-success{display:block}
.skel{height:14px;border-radius:var(--radius-xs);background:var(--field);margin:0 0 var(--space-4);position:relative;overflow:hidden}
.skel.w80{width:80%}
.skel.w60{width:60%}
.skel::after{content:"";position:absolute;inset:0;transform:translateX(-100%);background:linear-gradient(90deg,transparent,var(--line),transparent);animation:skelShimmer 1.5s var(--ease-in-out) infinite}
@keyframes skelShimmer{to{transform:translateX(100%)}}
.ui-err{display:flex;align-items:center;gap:var(--space-2);color:var(--bad);font-weight:var(--fw-500);margin:0 0 var(--space-4)}
.ui-ico svg{width:18px;height:18px}

@media (prefers-reduced-motion:reduce){
  *{animation:none!important;transition:none!important}
  .rm-at{opacity:1}
  .rm-travelled{stroke-dashoffset:0}
  .sidebar{transition:none}
}

/* ===== One site: shared header, docs layout, theme and motion ===== */
.hm-nav .menu-btn{display:none;margin-left:calc(var(--space-3) * -1)}
.topbar,.sidebar-head{display:none !important}
.sidebar{top:56px;background:var(--page);border-right:1px solid var(--line);z-index:30}
.search{padding:var(--space-7) var(--space-6) var(--space-4)}
.search input{background:transparent;border:1px solid var(--line);border-radius:var(--radius-sm);transition:border-color var(--dur-quick) var(--ease-out)}
.search input:focus-visible{outline:2px solid var(--ink);outline-offset:2px;border-color:var(--text)}
.nav .section > .stitle{font-size:0.8125rem;font-weight:var(--fw-500);letter-spacing:0;text-transform:none;color:var(--mute);padding:0 var(--space-3) var(--space-3)}
.nav .pl{color:var(--mute);border-radius:0;padding:5px var(--space-3);box-shadow:inset 1px 0 0 var(--line);transition:color var(--dur-quick) var(--ease-out),box-shadow var(--dur-quick) var(--ease-out)}
.nav .pl:hover{background:none;color:var(--text)}
.nav .pl.active{background:none;color:var(--text);font-weight:var(--fw-600);box-shadow:inset 2px 0 0 var(--text)}
.main .prose{padding-top:var(--space-10)}
.prose h1{font-size:clamp(2rem,4.2vw,2.75rem);line-height:1.05;letter-spacing:-.035em;font-weight:var(--fw-600);margin-bottom:var(--space-8)}
.prose h2{border-bottom:0;border-top:1px solid var(--line);padding:var(--space-7) 0 0;margin-top:var(--space-10);letter-spacing:-.02em}
.prose a{color:var(--text);text-decoration:underline;text-underline-offset:3px;text-decoration-color:var(--mute);transition:text-decoration-color var(--dur-quick) var(--ease-out)}
.prose a:hover{text-decoration-color:var(--text);text-decoration-thickness:2px}
.prose table{background:none;border-radius:0;box-shadow:none;border-top:1px solid var(--text)}
.prose th{background:none;font-size:0.8125rem;font-weight:var(--fw-500);color:var(--mute)}
.prose pre{border:1px solid var(--line)}
.prose blockquote{border-left:2px solid var(--text)}
@media (max-width:839px){
  .hm-nav .menu-btn{display:inline-flex}
  .sidebar{top:56px;background:var(--card);box-shadow:0 0 0 1px var(--line);border-right:1px solid var(--line)}
  body.nav-open{overflow:hidden}
  .main .prose{padding-top:var(--space-8)}
  .nav .pl{padding:12px var(--space-3)}
  #results li a{padding:12px var(--space-5)}
}
.menu-btn .i-x,.menu-btn[aria-expanded=true] .i-menu{display:none}
.menu-btn[aria-expanded=true] .i-x{display:inline-flex}

/* Theme switch: everything eases between light and dark. */
html.theme-anim,html.theme-anim *,html.theme-anim *::before,html.theme-anim *::after{transition:background-color var(--dur-slow) var(--ease-in-out),color var(--dur-slow) var(--ease-in-out),border-color var(--dur-slow) var(--ease-in-out),fill var(--dur-slow) var(--ease-in-out) !important}
::view-transition-old(root),::view-transition-new(root){animation-duration:var(--dur-slow);animation-timing-function:var(--ease-in-out)}
.theme-btn .icon{transition:transform var(--dur-base) var(--ease-spring)}
.theme-btn:active .icon{transform:rotate(-30deg) scale(.9)}


@media (prefers-reduced-motion:reduce){
  html.theme-anim *{transition:none !important}
}
@media (prefers-contrast:more){:root{--line:#767676}}
@media (forced-colors:active){.nav .pl.active{outline:2px solid CanvasText}.btn,.hm-btn{border:1px solid ButtonText}}
@media print{
  .hm-nav,.sidebar,.scrim,.skip,.theme-btn,.anchor,.sheet-panel,.sheet-scrim,.toast{display:none!important}
  .main{margin:0}.main .prose{max-width:none;padding:0}
  html,body{background:#fff!important;color:#000!important}
  .prose a{color:#000;text-decoration:underline}
  .prose a[href^="http"]::after{content:" (" attr(href) ")";font-size:.85em;word-break:break-all}
  pre,.tablewrap{white-space:pre-wrap;overflow:visible;border:1px solid #999;background:#fff!important;color:#000}
  pre code{white-space:pre-wrap}
  h2,h3{break-after:avoid}pre,table,img{break-inside:avoid}
}
"#;

pub const APP_JS: &str = r#"(function(){
  var root=document.documentElement;
  // Theme: one choice shared by the home page and every docs page.
  // Over http it lives in localStorage. Opened as files, it rides in ?theme= on each link.
  var KEY='assistx-theme';
  var media=window.matchMedia?matchMedia('(prefers-color-scheme: dark)'):null;
  function reduced(){return !!(window.matchMedia&&matchMedia('(prefers-reduced-motion: reduce)').matches);}
  function saved(){
    var m=/[?&]theme=(light|dark)/.exec(location.search)||/ax-theme=(light|dark)/.exec(window.name||'');
    var tab=m&&m[1],v=null;try{v=localStorage.getItem(KEY)||localStorage.getItem('assistx-docs-theme');}catch(e){}
    // On file:// the tab's value is newest; on http localStorage is shared, so it wins.
    if(location.protocol==='file:'&&tab)return tab;
    if(v==='light'||v==='dark')return v;
    return tab||null;}
  function system(){return media&&media.matches?'dark':'light';}
  function current(){return root.getAttribute('data-theme')||system();}
  function sync(){var d=current()==='dark';document.querySelectorAll('.theme-btn').forEach(function(b){b.setAttribute('aria-pressed',d?'true':'false');});}
  function apply(mode){if(mode==='light'||mode==='dark'){root.setAttribute('data-theme',mode);}else{root.removeAttribute('data-theme');}sync();}
  if(media&&media.addEventListener)media.addEventListener('change',sync);
  function save(mode){
    try{localStorage.setItem(KEY,mode);localStorage.removeItem('assistx-docs-theme');}catch(e){}
    window.name='ax-theme='+mode;
    // file:// pages (and Firefox/Zen, which clears window.name between them) only
    // keep what is in the address, so write the choice into this page's own URL too.
    if(location.protocol==='file:'){try{var u=new URL(location.href);u.searchParams.set('theme',mode);history.replaceState(history.state,'',u.href);}catch(e){}}
  }
  function switchTo(mode){
    if(reduced()){apply(mode);return;}
    if(document.startViewTransition){document.startViewTransition(function(){apply(mode);});return;}
    root.classList.add('theme-anim');apply(mode);setTimeout(function(){root.classList.remove('theme-anim');},400);
  }
  var first=saved();apply(first);if(first){save(first);}
  document.addEventListener('click',function(e){
    var t=e.target.closest('.theme-btn');
    if(t){e.preventDefault();var next=current()==='dark'?'light':'dark';save(next);switchTo(next);}
  });
  // Another tab changed it: follow along.
  window.addEventListener('storage',function(e){if(e.key===KEY&&(e.newValue==='light'||e.newValue==='dark'))switchTo(e.newValue);});
  window.addEventListener('pageshow',function(){var s=saved();if(s)apply(s);});
  // Keep the sidebar where it was, so changing page does not jump the list.
  var side=document.getElementById('sidebar');
  if(side){
    try{var top=sessionStorage.getItem('ax-side');if(top!==null)side.scrollTop=+top;}catch(e){}
    var act=side.querySelector('.pl.active');
    if(act){var r=act.getBoundingClientRect(),sr=side.getBoundingClientRect();if(r.top<sr.top||r.bottom>sr.bottom)act.scrollIntoView({block:'center'});}
    window.addEventListener('pagehide',function(){try{sessionStorage.setItem('ax-side',side.scrollTop);}catch(e){}});
  }
  document.addEventListener('click',function(e){
    if(e.defaultPrevented||e.button!==0||e.metaKey||e.ctrlKey||e.shiftKey||e.altKey)return;
    var a=e.target.closest('a[href]');if(!a||a.target||a.hasAttribute('download'))return;
    var href=a.getAttribute('href');if(!href||href.charAt(0)==='#'||/^(mailto:|tel:|javascript:)/i.test(href))return;
    var url=new URL(a.href,location.href);
    if(url.protocol!==location.protocol||url.host!==location.host)return;
    if(url.pathname===location.pathname&&url.hash)return;
    // file:// pages do not share storage, so carry the choice in the link.
    var mode=saved();if(location.protocol==='file:'&&mode){url.searchParams.set('theme',mode);}
    if(url.href!==a.href){e.preventDefault();location.href=url.href;}
  });
  // sidebar
  var sb=document.getElementById('sidebar'),scrim=document.getElementById('scrim');
  var menuBtn=document.querySelector('.menu-btn');
  if(menuBtn&&sb){menuBtn.setAttribute('aria-controls','sidebar');menuBtn.setAttribute('aria-expanded','false');}
  // On phones the closed sidebar is visibility:hidden, so focus has to move in when it opens and back to the button when it closes.
  function openSB(v,keep){if(!sb)return;sb.classList.toggle('open',v);scrim.classList.toggle('show',v);
    if(menuBtn){menuBtn.setAttribute('aria-expanded',v?'true':'false');menuBtn.setAttribute('aria-label',v?'Close navigation':'Open navigation');}
    document.body.classList.toggle('nav-open',v);
    Array.prototype.forEach.call(document.querySelectorAll('.skip,.hm-logo,.hm-nav nav,.theme-btn,#main,footer'),function(n){n.inert=v;});
    if(v){sb.setAttribute('role','dialog');sb.setAttribute('aria-modal','true');sb.setAttribute('aria-label','Navigation');var f=document.getElementById('q');if(f)f.focus();}
    else{sb.removeAttribute('role');sb.removeAttribute('aria-modal');sb.removeAttribute('aria-label');if(menuBtn&&!keep){menuBtn.focus();}}}
  // Growing past the phone layout with the menu open must not leave the page inert.
  if(window.matchMedia&&sb){var wide=window.matchMedia('(min-width:840px)');var onWide=function(e){if(e.matches&&sb.classList.contains('open'))openSB(false,true);};if(wide.addEventListener)wide.addEventListener('change',onWide);else if(wide.addListener)wide.addListener(onWide);}
  document.addEventListener('click',function(e){
    if(e.target.closest('.menu-btn')){openSB(!sb.classList.contains('open'));}
    else if(e.target===scrim||e.target.closest('[data-close-nav]')){openSB(false);}
  });
  document.addEventListener('keydown',function(e){if(!sb||!sb.classList.contains('open'))return;
    if(e.key==='Escape'){openSB(false);return;}
    if(e.key!=='Tab')return;
    var t=Array.prototype.slice.call(sb.querySelectorAll('a[href],button,input')).filter(function(x){return !x.disabled&&x.offsetParent!==null;});
    if(menuBtn)t.unshift(menuBtn);
    if(!t.length)return;var a=document.activeElement,i=t.indexOf(a);
    if(e.shiftKey&&i<=0){e.preventDefault();t[t.length-1].focus();}
    else if(!e.shiftKey&&(i<0||i===t.length-1)){e.preventDefault();t[0].focus();}});
  // search
  var input=document.getElementById('q'),results=document.getElementById('results');
  var data=null,base=root.getAttribute('data-root')||'';
  var q='';
  async function load(){if(data)return;try{var r=await fetch(base+'assets/search.json');data=await r.json();}catch(e){data=[];}}
  // Each word is scored on its own; a page must contain every word.
  function score(item,query){
    var words=query.toLowerCase().split(/\s+/).filter(Boolean),t=0;
    for(var i=0;i<words.length;i++){var w=words[i],p=0;
      if(item.title.toLowerCase().indexOf(w)>=0)p+=5;
      if(item.description&&item.description.toLowerCase().indexOf(w)>=0)p+=2;
      if(item.headings&&item.headings.toLowerCase().indexOf(w)>=0)p+=1;
      if(!p)return 0;t+=p;}
    return t;
  }
  function render(list){results.innerHTML='';list.slice(0,12).forEach(function(it){
    var li=document.createElement('li');var a=document.createElement('a');
    a.href=base+it.path;a.textContent=it.title;
    if(it.description){var s=document.createElement('span');s.className='rdesc';s.textContent=' — '+it.description;a.appendChild(s);}
    li.appendChild(a);results.appendChild(li);
  });results.hidden=list.length===0;
  if(qstat)qstat.textContent=q?(list.length?Math.min(list.length,12)+' results':'No results'):'';}
  var qstat=document.getElementById('qstat');
  if(results)results.setAttribute('aria-label','Search results');
  function clearSearch(){input.value='';q='';results.innerHTML='';results.hidden=true;if(qstat)qstat.textContent='';}
  if(input)input.addEventListener('keydown',function(e){
    var first=results.querySelector('a');
    if(e.key==='ArrowDown'&&first){e.preventDefault();first.focus();}
    else if(e.key==='Enter'&&first){e.preventDefault();first.click();}
    else if(e.key==='Escape'&&input.value){e.preventDefault();e.stopPropagation();clearSearch();}
  });
  if(results)results.addEventListener('keydown',function(e){
    var a=document.activeElement;if(!a||a.tagName!=='A')return;
    var li=a.parentNode;
    if(e.key==='ArrowDown'&&li.nextElementSibling){e.preventDefault();li.nextElementSibling.firstChild.focus();}
    else if(e.key==='ArrowUp'){e.preventDefault();if(li.previousElementSibling)li.previousElementSibling.firstChild.focus();else input.focus();}
    else if(e.key==='Escape'){e.preventDefault();e.stopPropagation();clearSearch();input.focus();}
  });
  if(input)input.addEventListener('input',function(){q=input.value.trim();if(!q){results.innerHTML='';results.hidden=true;return;}load().then(function(){
    var scored=[];for(var i=0;i<data.length;i++){var s=score(data[i],q);if(s>0)scored.push([s,data[i]]);}
    scored.sort(function(a,b){return b[0]-a[0];});render(scored.map(function(x){return x[1];}));
  });});
  // showcase interactions
  var sheetBack=null;
  document.addEventListener('keydown',function(e){if(e.key==='Escape'){var o=document.querySelector('.sheet-panel.open');if(o){var c=o.querySelector('[data-demo="sheet-close"]');if(c)c.click();}}});
  // Wide code blocks and screen strips scroll sideways, so the keyboard must be able to reach them.
  document.querySelectorAll('.hm-screens,.hm-code,.rm-timeline').forEach(function(el){if(!el.hasAttribute('tabindex')){el.tabIndex=0;el.setAttribute('role','region');el.setAttribute('aria-label',el.classList.contains('hm-screens')?'App screens':el.classList.contains('hm-code')?'Code':'Timeline');}});
  document.addEventListener('click',function(e){
    var b=e.target.closest('[data-demo]');
    if(!b)return;
    var kind=b.dataset.demo;
    if(kind==='play-motion'){document.querySelectorAll(b.dataset.target).forEach(function(m){m.classList.remove('run');void m.offsetWidth;m.classList.add('run');});}
    if(kind==='toast'){var t=document.querySelector(b.dataset.target);if(t){t.classList.add('show');setTimeout(function(){t.classList.remove('show');},3200);}}
    if(kind==='sheet-open'){var sh=document.querySelector(b.dataset.target);sh.classList.add('open');document.querySelector(b.dataset.scrim).classList.add('open');sheetBack=b;var fb=sh.querySelector('button');if(fb)fb.focus();}
    if(kind==='sheet-close'){document.querySelector(b.dataset.target).classList.remove('open');document.querySelector(b.dataset.scrim).classList.remove('open');if(sheetBack){sheetBack.focus();sheetBack=null;}}
    if(kind==='copy'){var val=b.dataset.copy||'';var t=document.querySelector(b.dataset.target);if(t){t.textContent='Copied '+val;t.classList.add('show');setTimeout(function(){t.classList.remove('show');},1600);}try{navigator.clipboard&&navigator.clipboard.writeText(val);}catch(err){}}
    if(kind==='ui-state'){var t=document.querySelector(b.dataset.target);if(t){t.dataset.state=b.dataset.state;}document.querySelectorAll('[data-demo="ui-state"][data-target="'+b.dataset.target+'"]').forEach(function(x){x.setAttribute('aria-pressed',x===b?'true':'false');});}
    if(kind==='buzz'){var pat=(b.dataset.pattern||'10').split(',').map(Number);try{navigator.vibrate&&navigator.vibrate(pat.length>1?pat:pat[0]);}catch(err){}b.classList.remove('buzz');void b.offsetWidth;b.classList.add('buzz');}
    if(kind==='demo-tab'){var nav=b.closest('.ph-nav');if(nav){nav.querySelectorAll('.demo-tab').forEach(function(x){x.setAttribute('aria-pressed',x===b?'true':'false');});}}
  });
})();
"#;
