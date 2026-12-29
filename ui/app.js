const invoke = window.__TAURI__ && window.__TAURI__.core ? window.__TAURI__.core.invoke : null;

const state = {
  range: "today",
  anchor: null,
  sel: null,
  data: null,
  lastPageKey: null,
  sys: null,
  expanded: null,
  detail: null,
  icons: new Map(),
  iconTries: new Map(),
  settings: null,
  view: "panel",
  settingsSection: "general",
  appsTab: "rules",
  manage: null,
  editingCatId: null,
  loadedOnce: false,
};

const $ = (id) => document.getElementById(id);
const pad = (n) => String(n).padStart(2, "0");
const WEEKDAYS = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

function parseDay(key) {
  const parts = String(key || "").split("-").map(Number);
  return new Date(parts[0], (parts[1] || 1) - 1, parts[2] || 1);
}

function fullDateLabel(dayKey) {
  const d = parseDay(dayKey);
  return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日 ${WEEKDAYS[d.getDay()]}`;
}

const KIND_LABEL = {
  ignore: "忽略应用",
  allow_bg: "允许后台",
  category: "改分类",
  rename: "改名",
  merge: "合并到",
};

const SECTION_TITLE = {
  general: "通用",
  capture: "采集与通知",
  data: "数据",
  apps: "应用管理",
  about: "关于",
};

function fmtDur(secs) {
  const s = Math.max(0, Math.round(secs || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h > 0) return `${h} 小时 ${m} 分`;
  if (m > 0) return `${m} 分钟`;
  if (s > 0) return `${s} 秒`;
  return "0 分钟";
}

function fmtHero(secs) {
  const s = Math.max(0, Math.round(secs || 0));
  if (s === 0) return "0 分钟";
  if (s < 60) return `${s} 秒`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} 分钟`;
  const h = Math.floor(m / 60);
  const mm = m % 60;
  return mm > 0 ? `${h} 小时 ${mm} 分` : `${h} 小时`;
}

function gb(bytes) {
  return (bytes / 1024 / 1024 / 1024).toFixed(1);
}

function toast(msg) {
  const el = $("toast");
  if (!el) return;
  el.textContent = msg;
  el.classList.add("show");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => el.classList.remove("show"), 2600);
}

function errorText(e) {
  return String(e == null ? "未知错误" : e).replace(/^Error:\s*/, "").slice(0, 160);
}

function initials(name) {
  const s = (name || "?").trim();
  return s ? s.slice(0, 1).toUpperCase() : "?";
}

function escapeHtml(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

function safeColor(c) {
  return /^#[0-9a-fA-F]{6}$/.test(String(c || "")) ? c : "#9A9AA0";
}

function hexToRgba(color, alpha) {
  const s = String(color || "").trim();
  if (/^#[0-9a-fA-F]{6}$/.test(s)) {
    const r = parseInt(s.slice(1, 3), 16);
    const g = parseInt(s.slice(3, 5), 16);
    const b = parseInt(s.slice(5, 7), 16);
    return `rgba(${r},${g},${b},${alpha})`;
  }
  if (/^#[0-9a-fA-F]{3}$/.test(s)) {
    const r = parseInt(s[1] + s[1], 16);
    const g = parseInt(s[2] + s[2], 16);
    const b = parseInt(s[3] + s[3], 16);
    return `rgba(${r},${g},${b},${alpha})`;
  }
  return s;
}

function renderNotice() {
  const bar = $("noticeBar");
  if (!bar) return;
  const s = state.settings;
  if (!s) {
    bar.className = "notice hidden";
    bar.innerHTML = "";
    return;
  }
  if (s.collector_alive === false) {
    bar.className = "notice danger";
    bar.innerHTML = `<div class="notice-text">采集未运行，正在显示最后一次成功数据。</div>`;
    $("statusLine").textContent = "采集未运行";
    return;
  }
  if (s.paused) {
    bar.className = "notice";
    bar.innerHTML = `<div class="notice-text">采集已暂停，休息时间不会计入。</div><button class="btn small primary" id="noticeResumeBtn">恢复采集</button>`;
    const btn = $("noticeResumeBtn");
    if (btn) btn.addEventListener("click", () => togglePause(false));
    return;
  }
  bar.className = "notice hidden";
  bar.innerHTML = "";
}

async function togglePause(next) {
  if (!invoke) return;
  try {
    await invoke("set_paused", { paused: next });
    await loadSettings();
    await refresh();
    toast(next ? "已暂停采集，休息时间不会计入" : "已恢复采集");
  } catch (e) {
    toast("操作失败：" + errorText(e));
  }
}

async function refresh() {
  if (document.hidden) return;
  if (!invoke) {
    $("statusLine").textContent = "请在应用窗口中使用（未检测到 Tauri 接口）";
    $("panelView").classList.remove("loading");
    return;
  }
  try {
    let data = await invoke("dashboard", {
      range: state.range,
      sel: state.sel || null,
      anchor: state.anchor || null,
    });
    if (
      data.sel &&
      !(data.buckets || []).some((b) => b.key === data.sel && !b.future)
    ) {
      state.sel = null;
      data = await invoke("dashboard", {
        range: state.range,
        sel: null,
        anchor: state.anchor || null,
      });
    }
    state.anchor = data.is_current ? null : data.anchor;
    const pageKey = `${data.range}|${data.anchor}|${data.is_current}`;
    if (state.lastPageKey !== pageKey) {
      state.lastPageKey = pageKey;
      state.detail = null;
    }
    state.data = data;
    state.loadedOnce = true;
    $("panelView").classList.remove("loading");
    renderDashboard(data);
    renderIcons(data.apps);
    renderNotice();
    if (state.expanded) {
      await loadDetail(state.expanded);
    }
  } catch (e) {
    $("panelView").classList.remove("loading");
    $("statusLine").textContent = "读取失败：" + errorText(e).slice(0, 80);
  }
}

async function refreshSystem() {
  if (document.hidden) return;
  if (!invoke) return;
  try {
    const sys = await invoke("system");
    state.sys = sys;
    renderSystem(sys);
  } catch (e) {
    /* ignore */
  }
}

function pageTitle(d) {
  if (d.is_current) {
    return d.range === "week" ? "本周使用" : d.range === "month" ? "本月使用" : "今日使用";
  }
  const startKey = d.period_start || d.anchor;
  const day = parseDay(startKey);
  if (d.range === "today") return `${day.getMonth() + 1}月${day.getDate()}日使用`;
  if (d.range === "week") return "当周使用";
  return `${day.getFullYear()}年${day.getMonth() + 1}月使用`;
}

function pageCaption(d) {
  const startKey = d.period_start || d.anchor;
  const s = parseDay(startKey);
  if (d.range === "today") {
    return `${s.getMonth() + 1}月${s.getDate()}日 ${WEEKDAYS[s.getDay()]}`;
  }
  if (d.range === "week") {
    const e = parseDay(d.period_end || startKey);
    if (s.getFullYear() === e.getFullYear()) {
      return `${s.getFullYear()}年${s.getMonth() + 1}月${s.getDate()}日 – ${e.getMonth() + 1}月${e.getDate()}日`;
    }
    return `${s.getFullYear()}年${s.getMonth() + 1}月${s.getDate()}日 – ${e.getFullYear()}年${e.getMonth() + 1}月${e.getDate()}日`;
  }
  return `${s.getFullYear()}年${s.getMonth() + 1}月`;
}

function selShortLabel(sel, range) {
  if (range === "today") return sel.length >= 16 ? sel.slice(11, 16) : sel;
  const d = parseDay(String(sel).slice(0, 10));
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

function bucketDayKey(bucket) {
  return String(bucket.key || "").slice(0, 10);
}

function bucketHour(bucket, range) {
  return range === "today" ? Number(String(bucket.key || "").slice(11, 13)) : null;
}

function barTitle(bucket, d) {
  const dayKey = bucketDayKey(bucket);
  if (d.range === "today") {
    const h = bucketHour(bucket, "today");
    return `${fullDateLabel(dayKey)} ${pad(h)}:00–${pad(h + 1)}:00`;
  }
  return fullDateLabel(dayKey);
}

function barAria(bucket, d) {
  const base = `${barTitle(bucket, d)}，前台 ${fmtDur(bucket.fg)}，打开 ${bucket.opens} 次，通知 ${bucket.notif} 条`;
  return bucket.future ? `${base}，尚未发生` : base;
}

function tickLabel(bucket, d) {
  if (d.range === "today") {
    const h = bucketHour(bucket, "today");
    return h % 3 === 0 ? String(h) : "";
  }
  const dayKey = bucketDayKey(bucket);
  if (d.range === "week") return WEEKDAYS[parseDay(dayKey).getDay()];
  const dom = parseDay(dayKey).getDate();
  return dom === 1 || dom % 5 === 0 ? String(dom) : "";
}

function showTooltip(index, el) {
  const d = state.data;
  const bucket = d && d.buckets && d.buckets[index];
  if (!bucket) return;
  const tip = $("barTooltip");
  if (!tip) return;
  const rows = `
      <div class="tip-row"><span>前台用量</span><b>${escapeHtml(fmtDur(bucket.fg))}</b></div>
      <div class="tip-row"><span>打开次数</span><b>${bucket.opens} 次</b></div>
      <div class="tip-row"><span>通知</span><b>${bucket.notif} 条</b></div>`;
  tip.innerHTML = `<div class="tip-head">${escapeHtml(barTitle(bucket, d))}</div>${rows}${bucket.future ? '<div class="tip-note">尚未发生</div>' : ""}`;
  tip.hidden = false;
  const rect = el.getBoundingClientRect();
  const tipRect = tip.getBoundingClientRect();
  let left = rect.left + rect.width / 2 - tipRect.width / 2;
  let top = rect.top - tipRect.height - 8;
  if (top < 8) top = rect.bottom + 8;
  left = Math.max(8, Math.min(window.innerWidth - tipRect.width - 8, left));
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(top)}px`;
}

function hideTooltip() {
  const tip = $("barTooltip");
  if (tip) tip.hidden = true;
}

function renderDashboard(d) {
  $("rangeLabel").textContent = pageTitle(d);
  $("heroValue").textContent = fmtHero(d.total);
  $("heroUnit").textContent = "";
  $("heroSub").textContent =
    `在电脑前 ${d.active_text || "0 分钟"} · 后台 ${d.total_bg_text || "0 分钟"}`;

  const todayTotal = d.today_fg != null ? d.today_fg : d.total;
  $("statusLine").textContent =
    `${d.paused ? "采集已暂停" : "正在采集"} · 今日 ${fmtDur(todayTotal)} · 有效记录 ${d.advice ? d.advice.days : 0} 天`;

  document.querySelectorAll("#rangeSeg button").forEach((btn) => {
    const active = btn.dataset.range === d.range;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
  });

  renderTimeline(d);
  renderMetrics(d);
  renderApps(d);
  renderNotifSources(d);
  renderAdvice(d);
}

function renderTimeline(d) {
  const chart = $("timelineChart");
  const buckets = d.buckets || [];
  $("periodCaption").textContent = pageCaption(d);

  const returnBtn = $("returnBtn");
  returnBtn.textContent = d.range === "today" ? "回到今天" : d.range === "week" ? "回到本周" : "回到本月";
  returnBtn.classList.toggle("is-hidden", !!d.is_current);

  $("timelineHint").textContent = d.sel
    ? `已选 ${selShortLabel(d.sel, d.range)}`
    : "点击柱子筛选";

  $("prevBtn").disabled = !d.can_prev;
  $("nextBtn").disabled = !d.can_next;

  chart.classList.remove("range-today", "range-week", "range-month");
  chart.classList.add("range-" + d.range);
  chart.style.setProperty("--n", String(buckets.length));

  const yLabels = d.range === "today"
    ? ["60 分钟", "30 分钟", "0"]
    : ["24 小时", "16 小时", "8 小时", "0"];
  $("yAxis").innerHTML = yLabels.map((label) => `<span>${escapeHtml(label)}</span>`).join("");

  hideTooltip();
  const maxSeconds = d.range === "today" ? 3600 : 86400;
  $("bars").innerHTML = buckets.map((bucket, index) => {
    const classes = ["bar"];
    if (bucket.future) classes.push("future");
    else if (bucket.total <= 0) classes.push("zero");
    if (bucket.current) classes.push("current");
    if (d.sel === bucket.key) classes.push("selected");
    const level = Math.max(0, Math.min(1, bucket.total / maxSeconds));
    const water = !bucket.future && bucket.total > 0
      ? `<span class="water" style="--level:${level.toFixed(4)}"></span>`
      : "";
    const futureAttr = bucket.future ? ' aria-disabled="true"' : "";
    return `<button type="button" class="${classes.join(" ")}" data-index="${index}" aria-label="${escapeHtml(barAria(bucket, d))}" aria-pressed="${d.sel === bucket.key ? "true" : "false"}"${futureAttr}><span class="cup">${water}</span></button>`;
  }).join("");

  $("xAxis").innerHTML = buckets
    .map((bucket) => `<span>${escapeHtml(tickLabel(bucket, d))}</span>`)
    .join("");
}

function renderMetrics(d) {
  const m = d.metrics || {};
  const periodWord = d.range === "today" ? "当日" : d.range === "week" ? "当周" : "当月";
  const windowText = d.sel ? "仅选中时段" : periodWord;
  const notifText = d.sel
    ? `本时段通知 ${m.notif || 0} 条`
    : `${windowText}通知 ${m.notif || 0} 条`;
  const items = [
    { k: "在电脑前", v: fmtDur(m.active), s: "键鼠离开 5 分钟暂停计时" },
    { k: "前台时长", v: m.fg_text || "0 分钟", s: windowText },
    { k: "后台时长", v: m.bg_text || "0 分钟", s: "进程在跑但不在前台" },
    { k: "打开次数", v: String(m.opens || 0), s: notifText },
  ];
  $("metrics").innerHTML = items
    .map((i) => `<div class="metric"><div class="k">${escapeHtml(i.k)}</div><div class="v">${escapeHtml(i.v)}</div><div class="s">${escapeHtml(i.s)}</div></div>`)
    .join("");
}

function renderApps(d) {
  const list = $("appList");
  $("appsHint").textContent = d.sel
    ? `仅显示 ${selShortLabel(d.sel, d.range)} 的数据 · 共 ${d.apps.length} 个`
    : `${d.apps.length} 个应用 · 前台时长按比例显示`;

  if (!d.apps.length) {
    list.innerHTML = `<div class="empty">这个时段还没有记录到使用数据。</div>`;
    return;
  }
  const scrollTop = list.scrollTop;
  const winScroll = window.scrollY;
  list.innerHTML = "";
  const cap = d.range === "today" ? "当日分时" : d.range === "week" ? "当周每日" : "当月每日";
  d.apps.forEach((a) => {
    const row = document.createElement("button");
    row.className = "app-row";
    row.dataset.app = a.app;
    const icon = state.icons.get(a.app) || "";
    const bgOnly = !!a.background_only;
    const mainTime = bgOnly ? a.bg_text : a.fg_text;
    const subParts = [];
    if (!bgOnly && a.bg > 0.5) subParts.push(`后台 ${a.bg_text}`);
    subParts.push(`打开 ${a.opens}`);
    if (a.notif > 0) subParts.push(`通知 ${a.notif}`);
    const color = safeColor(a.color);
    row.innerHTML = `
      <div class="app-ico">${icon ? `<img src="${icon}" alt="">` : initials(a.name)}</div>
      <div class="app-mid">
        <div class="app-name">${escapeHtml(a.name)}<span class="cat"><i style="background:${color}"></i>${escapeHtml(a.category)}</span>${bgOnly ? '<span class="cat bg">后台</span>' : ""}</div>
        <div class="app-bar"><i style="width:${Math.max(2, Math.min(100, a.pct))}%"></i></div>
      </div>
      <div class="app-right">
        <div class="app-time">${mainTime}</div>
        <div class="app-sub">${subParts.join(" · ")}</div>
      </div>`;
    row.title = `前台 ${a.fg_text} · 后台 ${a.bg_text}`;
    row.addEventListener("click", () => toggleApp(a.app));
    list.appendChild(row);
    if (state.expanded === a.app) {
      const det = document.createElement("div");
      det.className = "app-detail";
      det.innerHTML = `<div class="detail-cap">${cap}</div><canvas data-app="${escapeHtml(a.app)}"></canvas>`;
      list.appendChild(det);
      requestAnimationFrame(() => {
        const canvas = det.querySelector("canvas");
        if (canvas && state.detail) drawDetail(canvas);
      });
    }
  });
  list.scrollTop = scrollTop;
  window.scrollTo(0, winScroll);
}

async function renderIcons(apps) {
  if (!invoke) return;
  if (!state.iconTries) state.iconTries = new Map();
  const missing = apps
    .map((a) => a.app)
    .filter((k) => !state.icons.has(k) && (state.iconTries.get(k) || 0) < 4);
  if (!missing.length) return;
  await Promise.all(
    missing.map(async (app) => {
      try {
        const data = await invoke("icon", { app });
        if (data) {
          state.icons.set(app, data);
        } else {
          state.iconTries.set(app, (state.iconTries.get(app) || 0) + 1);
        }
      } catch (e) {
        state.iconTries.set(app, (state.iconTries.get(app) || 0) + 1);
      }
    })
  );
  document.querySelectorAll("#appList .app-row").forEach((row) => {
    const app = row.dataset.app;
    const icon = app && state.icons.get(app);
    if (!icon) return;
    const cell = row.querySelector(".app-ico");
    if (cell && !cell.querySelector("img")) {
      const img = document.createElement("img");
      img.src = icon;
      img.alt = "";
      cell.textContent = "";
      cell.appendChild(img);
    }
  });
}

function toggleApp(app) {
  if (state.expanded === app) {
    state.expanded = null;
    state.detail = null;
  } else {
    state.expanded = app;
    state.detail = null;
  }
  if (state.data) renderApps(state.data);
  if (state.expanded) loadDetail(app);
}

async function loadDetail(app) {
  if (!invoke || !state.expanded || state.expanded !== app) return;
  const range = state.data ? state.data.range : state.range;
  const anchor = state.anchor || null;
  const reqKey = `${range}|${anchor || ""}`;
  try {
    const detail = await invoke("app_detail", { app, range, anchor });
    const curKey = `${state.data ? state.data.range : state.range}|${state.anchor || ""}`;
    if (state.expanded !== app || reqKey !== curKey) return;
    state.detail = detail;
    const canvas = document.querySelector(`.app-detail canvas[data-app="${CSS.escape(app)}"]`);
    if (canvas) drawDetail(canvas);
  } catch (e) {
    /* ignore */
  }
}

function drawDetail(canvas) {
  if (!canvas || !state.detail) return;
  const points = state.detail.points || [];
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth || 400;
  const h = 96;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext("2d");
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, w, h);
  const css = getComputedStyle(document.documentElement);
  const ink = css.getPropertyValue("--text-3").trim() || "#9a9aa0";
  const line = css.getPropertyValue("--surface-2").trim() || "#ececf1";
  const primary = css.getPropertyValue("--primary").trim() || "#5856d6";
  const max = Math.max(1, ...points.map((p) => p.value));
  const baseY = h - 12;
  ctx.fillStyle = line;
  ctx.fillRect(0, baseY + 1, w, 1);
  if (!points.some((p) => p.value > 0)) {
    ctx.fillStyle = ink;
    ctx.font = "11px sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText("该时段无记录", w / 2, (h - 12) / 2);
    return;
  }
  const gap = points.length > 14 ? 2 : 4;
  const slot = (w - gap * (points.length - 1)) / points.length;
  const barW = Math.max(2, slot);
  points.forEach((p, i) => {
    const x = i * (barW + gap);
    if (p.value > 0) {
      const bh = Math.max(2, (p.value / max) * (baseY - 6));
      const grad = ctx.createLinearGradient(0, baseY - bh, 0, baseY);
      grad.addColorStop(0, primary);
      grad.addColorStop(1, hexToRgba(primary, 0.35));
      ctx.fillStyle = grad;
      const r = Math.min(3, barW / 2, bh);
      ctx.beginPath();
      ctx.roundRect(x, baseY - bh, barW, bh, [r, r, 0, 0]);
      ctx.fill();
    }
    if (p.label) {
      ctx.fillStyle = ink;
      ctx.font = "9px sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "alphabetic";
      ctx.fillText(p.label, x + barW / 2, h - 1);
    }
  });
}

function renderNotifSources(d) {
  const box = $("notifSources");
  const total = d.total_notif || 0;
  $("notifHint").textContent = total ? `${total} 条` : "本时段无通知";
  if (!d.notif_sources.length) {
    box.innerHTML = `<div class="empty">这段时间没有收到通知。</div>`;
    return;
  }
  box.innerHTML = d.notif_sources
    .map((s) => {
      const title = (s.titles && s.titles[0]) || "";
      return `<div class="src-row">
        <div class="src-top"><b>${escapeHtml(s.name)}</b><span>${s.count} 条</span></div>
        ${title ? `<div class="src-title">${escapeHtml(title)}</div>` : ""}
      </div>`;
    })
    .join("");
}

function renderAdvice(d) {
  const adv = d.advice || {};
  $("adviceHint").textContent = adv.locked ? "数据不足" : adv.message || "";
  if (adv.locked) {
    $("advice").innerHTML = `<div class="locked">${escapeHtml(adv.message || "")}<br>满 3 天后会根据真实记录给出针对性建议。</div>`;
    return;
  }
  $("advice").innerHTML = (adv.items || [])
    .map(
      (i) => `<div class="advice-item">
        <div class="t"><span class="dot ${i.level}"></span>${escapeHtml(i.title)}</div>
        <div class="d">${escapeHtml(i.text)}</div>
      </div>`
    )
    .join("");
}

function arc(el, pct, color) {
  const r = 42;
  const c = 2 * Math.PI * r;
  const v = Math.max(0, Math.min(100, pct || 0));
  el.setAttribute("stroke-dasharray", `${(c * v) / 100} ${c}`);
  el.setAttribute("stroke", color);
}

function renderSystem(s) {
  if (!s) return;
  const cpu = Math.round(s.cpu5 || 0);
  const mem = Math.round(s.mem5 || 0);
  const css = getComputedStyle(document.documentElement);
  const primary = css.getPropertyValue("--primary").trim() || "#5856d6";
  const info = css.getPropertyValue("--info").trim() || "#32ade6";
  const danger = css.getPropertyValue("--danger").trim() || "#ff3b30";
  const selection = css.getPropertyValue("--selection").trim() || "#ff9f0a";
  const cpuColor = cpu >= 90 ? danger : cpu >= 80 ? selection : primary;
  const memColor = mem >= 90 ? danger : mem >= 80 ? selection : info;
  arc($("cpuArc"), cpu, cpuColor);
  arc($("memArc"), mem, memColor);
  $("cpuNum").textContent = s.available ? cpu + "%" : "—";
  $("memNum").textContent = s.available ? mem + "%" : "—";
  $("cpuSub").textContent = `${s.cores || 1} 核`;
  $("memSub").textContent = s.mem_total ? `${gb(s.mem_used)} / ${gb(s.mem_total)} GB` : "";
  $("sysHint").textContent = s.available ? "实时 · 2 秒刷新" : "采集未运行";
  $("sysLeft").textContent = s.available
    ? `本工具 ${Number(s.self_cpu).toFixed(1)}% CPU · ${Math.round(s.self_mem / 1024 / 1024)} MB`
    : "等待采样";
  $("sysRight").textContent = s.available ? "最近 60 秒" : "";
  drawSpark(s);
}

function drawSpark(s) {
  const canvas = $("spark");
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth || 320;
  const h = 62;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext("2d");
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, w, h);
  const cpus = s.cpu_series || [];
  const mems = s.mem_series || [];
  if (!cpus.length) return;
  const css = getComputedStyle(document.documentElement);
  const primary = css.getPropertyValue("--primary").trim() || "#6d6af7";
  const info = css.getPropertyValue("--info").trim() || "#32ade6";
  const draw = (arr, color) => {
    ctx.beginPath();
    arr.forEach((v, i) => {
      const x = (i / Math.max(1, arr.length - 1)) * w;
      const y = h - 4 - (Math.max(0, Math.min(100, v)) / 100) * (h - 8);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
    ctx.strokeStyle = color;
    ctx.lineWidth = 1.6;
    ctx.stroke();
  };
  draw(mems, info);
  draw(cpus, primary);
}

function applyTheme(mode) {
  const m = mode === "light" || mode === "dark" ? mode : "system";
  document.documentElement.setAttribute("data-theme", m);
  try {
    window.localStorage.setItem("screentime-theme", m);
  } catch (e) {
    /* ignore storage failures */
  }
  return m;
}

async function loadSettings() {
  if (!invoke) return;
  try {
    state.settings = await invoke("get_settings");
    const s = state.settings;
    const theme = applyTheme(s.theme || "system");
    $("themeSelect").value = theme;
    $("pauseSwitch").setAttribute("aria-checked", s.paused ? "false" : "true");
    $("captureStateText").textContent = s.paused ? "已暂停" : "采集中";
    $("autostartSwitch").setAttribute("aria-checked", s.autostart ? "true" : "false");

    $("titleCaptureSwitch").setAttribute("aria-checked", s.title_capture ? "true" : "false");
    $("notifPauseSwitch").setAttribute("aria-checked", s.notif_paused ? "true" : "false");
    $("collectorStatus").textContent = s.collector_alive ? "采集线程运行中" : "采集线程未运行";
    $("collectorDot").classList.toggle("off", !s.collector_alive);
    const ri = $("retentionInput");
    if (document.activeElement !== ri) ri.value = String(s.retention_days || 0);
    $("aboutVersion").textContent = s.version || "—";
    $("dataDirPath").textContent = s.data_dir || "—";
    renderNotice();
  } catch (e) {
    /* ignore */
  }
}

function switchView(view) {
  state.view = view;
  $("panelView").classList.toggle("hidden", view !== "panel");
  $("settingsView").classList.toggle("hidden", view !== "settings");
  $("settingsBtn").classList.toggle("on", view === "settings");
  if (view === "settings") {
    setSettingsSection(state.settingsSection);
    loadSettings();
    loadManageData();
  } else {
    refresh();
  }
}

function setSettingsSection(section) {
  state.settingsSection = section;
  $("settingsTitle").textContent = SECTION_TITLE[section] || "设置";
  document.querySelectorAll("#settingsNav .nav-item").forEach((b) => {
    b.classList.toggle("active", b.dataset.section === section);
  });
  document.querySelectorAll(".settings-section").forEach((el) => {
    el.classList.toggle("hidden", el.dataset.section !== section);
  });
  if (section === "apps") {
    setAppsTab(state.appsTab);
    loadManageData();
  }
}

function setAppsTab(tab) {
  state.appsTab = tab === "categories" ? "categories" : "rules";
  document.querySelectorAll("[data-apps-tab]").forEach((b) => {
    const active = b.dataset.appsTab === state.appsTab;
    b.classList.toggle("active", active);
    b.setAttribute("aria-selected", active ? "true" : "false");
  });
  $("appsRulesPane").classList.toggle("hidden", state.appsTab !== "rules");
  $("appsCategoriesPane").classList.toggle("hidden", state.appsTab !== "categories");
}

async function loadManageData() {
  if (!invoke) return;
  try {
    state.manage = await invoke("manage_data");
    renderManage();
  } catch (e) {
    toast("读取规则失败：" + errorText(e));
  }
}

function appNameMap() {
  const map = new Map();
  (state.manage && state.manage.apps ? state.manage.apps : []).forEach((a) => map.set(a.app, a.name));
  return map;
}

function renderManage() {
  const m = state.manage;
  if (!m) return;
  const dl = $("knownApps");
  dl.innerHTML = m.apps
    .map((a) => `<option value="${escapeHtml(a.app)}">${escapeHtml(a.name)}</option>`)
    .join("");

  // rules list
  const rulesBox = $("rulesList");
  if (!m.rules.length) {
    rulesBox.innerHTML = `<div class="empty-row">暂无规则</div>`;
  } else {
    const names = appNameMap();
    rulesBox.innerHTML = m.rules
      .map((r) => {
        const action =
          r.kind === "ignore" ? "恢复" : r.kind === "merge" ? "撤销合并" : r.kind === "allow_bg" ? "移除" : "删除";
        let valueText = "";
        if (r.kind === "merge" && r.value) {
          valueText = `→ ${escapeHtml(names.get(r.value) || r.value)} (${escapeHtml(r.value)})`;
        } else if (r.value) {
          valueText = `→ ${escapeHtml(r.value)}`;
        }
        return `<div class="manage-row">
          <div class="manage-main">
            <span class="badge kind">${escapeHtml(KIND_LABEL[r.kind] || r.kind)}</span>
            <span class="exe">${escapeHtml(r.pattern)}</span>
            ${valueText ? `<span>${valueText}</span>` : ""}
          </div>
          <button class="btn small ${r.kind === "ignore" || r.kind === "merge" ? "" : "danger"}" data-rule-id="${r.id}">${action}</button>
        </div>`;
      })
      .join("");
  }

  // categories
  const builtin = m.categories.filter((c) => c.builtin);
  const custom = m.categories.filter((c) => !c.builtin);
  $("builtinCats").innerHTML = builtin
    .map(
      (c) => `<div class="cat-item"><span class="cat-name"><i class="cat-dot" style="background:${safeColor(c.color)}"></i>${escapeHtml(c.name)}</span></div>`
    )
    .join("");
  if (!custom.length) {
    $("customCats").innerHTML = `<div class="empty-row">暂无自定义分类</div>`;
  } else {
    $("customCats").innerHTML = custom
      .map(
        (c) => `<div class="cat-item">
          <span class="cat-name"><i class="cat-dot" style="background:${safeColor(c.color)}"></i>${escapeHtml(c.name)}</span>
          <span class="inline-form">
            <button class="btn small" data-cat-edit="${c.id}">编辑</button>
            <button class="btn small danger" data-cat-del="${c.id}" data-cat-name="${escapeHtml(c.name)}">删除</button>
          </span>
        </div>`
      )
      .join("");
  }
  updateRuleValueControl();
}

function updateRuleValueControl() {
  const kind = $("ruleKind").value;
  const field = $("ruleValueField");
  const label = $("ruleValueLabel");
  const sel = $("ruleValueSelect");
  const inp = $("ruleValueInput");
  sel.classList.add("hidden");
  inp.classList.add("hidden");
  field.classList.remove("hidden");
  const m = state.manage;
  if (kind === "ignore" || kind === "allow_bg") {
    field.classList.add("hidden");
    return;
  }
  if (kind === "category") {
    label.textContent = "分类";
    sel.innerHTML = (m ? m.categories : [])
      .map((c) => `<option value="${escapeHtml(c.name)}">${escapeHtml(c.name)}${c.builtin ? "（内置）" : ""}</option>`)
      .join("");
    sel.classList.remove("hidden");
  } else if (kind === "rename") {
    label.textContent = "显示名";
    inp.placeholder = "新的显示名称";
    inp.classList.remove("hidden");
  } else if (kind === "merge") {
    label.textContent = "合并到";
    const opts = (m ? m.apps : []).map(
      (a) => `<option value="${escapeHtml(a.app)}">${escapeHtml(a.name)} (${escapeHtml(a.app)})</option>`
    );
    sel.innerHTML = `<option value="">请选择目标应用…</option>` + opts.join("");
    sel.classList.remove("hidden");
  }
}

function showFormError(id, msg) {
  const el = $(id);
  if (!el) return;
  if (!msg) {
    el.classList.add("hidden");
    el.textContent = "";
  } else {
    el.classList.remove("hidden");
    el.textContent = msg;
  }
}

function setBtnLoading(btn, loading, text) {
  if (!btn) return;
  if (loading) {
    if (!btn.dataset.label) btn.dataset.label = btn.textContent;
    btn.disabled = true;
    btn.textContent = text || "处理中…";
  } else {
    btn.disabled = false;
    if (btn.dataset.label) {
      btn.textContent = btn.dataset.label;
      delete btn.dataset.label;
    }
  }
}

function countsText(p) {
  if (!p) return "";
  const total = (p.usage || 0) + (p.active || 0) + (p.sessions || 0) + (p.notifications || 0);
  return total > 0 ? `，清理 ${total} 条旧记录` : "，没有需要清理的旧记录";
}

async function saveRule() {
  showFormError("ruleError", "");
  const kind = $("ruleKind").value;
  const pattern = $("rulePattern").value.trim();
  if (!pattern) {
    showFormError("ruleError", "请输入应用 exe 名，例如 chrome.exe");
    return;
  }
  let value = null;
  if (kind === "category" || kind === "merge") value = $("ruleValueSelect").value;
  else if (kind === "rename") value = $("ruleValueInput").value.trim();
  if ((kind === "category" || kind === "merge" || kind === "rename") && !value) {
    showFormError("ruleError", "请填写或选择规则的值");
    return;
  }
  const btn = $("saveRuleBtn");
  setBtnLoading(btn, true, "保存中…");
  try {
    await invoke("save_rule", { kind, pattern, value });
    toast("规则已保存，立即生效");
    $("rulePattern").value = "";
    if (kind === "rename") $("ruleValueInput").value = "";
    await loadManageData();
    refresh();
  } catch (e) {
    showFormError("ruleError", errorText(e));
  } finally {
    setBtnLoading(btn, false);
  }
}

async function saveCategory() {
  showFormError("catError", "");
  const name = $("catName").value.trim();
  const color = $("catColor").value;
  if (!name) {
    showFormError("catError", "请输入分类名称");
    return;
  }
  const btn = $("saveCatBtn");
  setBtnLoading(btn, true, "保存中…");
  try {
    await invoke("save_category", { id: state.editingCatId, name, color });
    toast(state.editingCatId ? "分类已更新" : "分类已添加");
    state.editingCatId = null;
    $("catName").value = "";
    $("cancelCatBtn").classList.add("hidden");
    await loadManageData();
    refresh();
  } catch (e) {
    showFormError("catError", errorText(e));
  } finally {
    setBtnLoading(btn, false);
  }
}

function bindSettingsEvents() {
  $("themeSelect").addEventListener("change", async () => {
    if (!invoke) return;
    const mode = $("themeSelect").value;
    try {
      const res = await invoke("set_theme", { mode });
      applyTheme(res && res.theme ? res.theme : mode);
      await refreshSystem();
      if (state.view === "panel") await refresh();
      else if (state.expanded) await loadDetail(state.expanded);
      toast("主题已切换");
    } catch (e) {
      toast("切换主题失败：" + errorText(e));
      loadSettings();
    }
  });
  $("titleCaptureSwitch").addEventListener("click", async () => {
    if (!invoke) return;
    const next = $("titleCaptureSwitch").getAttribute("aria-checked") !== "true";
    try {
      await invoke("set_title_capture", { enabled: next });
      await loadSettings();
      toast(next ? "已开启窗口标题采集（仅本地保存）" : "已关闭窗口标题采集");
    } catch (e) {
      toast("操作失败：" + errorText(e));
      loadSettings();
    }
  });
  $("notifPauseSwitch").addEventListener("click", async () => {
    if (!invoke) return;
    const next = $("notifPauseSwitch").getAttribute("aria-checked") !== "true";
    try {
      await invoke("set_notif_paused", { paused: next });
      await loadSettings();
      toast(next ? "已暂停通知采集" : "已恢复通知采集");
    } catch (e) {
      toast("操作失败：" + errorText(e));
      loadSettings();
    }
  });
  $("saveRetentionBtn").addEventListener("click", async () => {
    if (!invoke) return;
    const days = Number($("retentionInput").value);
    if (!Number.isFinite(days) || days < 0 || (days !== 0 && days < 30)) {
      toast("保留天数需为 0（永久）或至少 30 天");
      return;
    }
    const btn = $("saveRetentionBtn");
    setBtnLoading(btn, true, "保存中…");
    try {
      const res = await invoke("set_retention", { days: Math.round(days) });
      toast(`保留期已保存${countsText(res.pruned)}`);
      await loadSettings();
      refresh();
    } catch (e) {
      toast("保存失败：" + errorText(e));
    } finally {
      setBtnLoading(btn, false);
    }
  });
  $("pruneBtn").addEventListener("click", async () => {
    if (!invoke) return;
    try {
      const ok = await invoke("confirm_action", {
        title: "立即清理",
        message: "将按当前保留期立即删除旧数据，且不可恢复（导出与备份文件不受影响）。是否继续？",
      });
      if (!ok) return;
      const btn = $("pruneBtn");
      setBtnLoading(btn, true, "清理中…");
      try {
        const res = await invoke("prune_now");
        toast(`清理完成${countsText(res.pruned)}`);
        refresh();
      } finally {
        setBtnLoading(btn, false);
      }
    } catch (e) {
      toast("清理失败：" + errorText(e));
    }
  });
  $("exportBtn").addEventListener("click", async () => {
    if (!invoke) return;
    const btn = $("exportBtn");
    setBtnLoading(btn, true, "正在导出…");
    try {
      const res = await invoke("export_data");
      if (res && res.cancelled) return;
      toast(`已导出 ${res.summary_rows} 条汇总、${res.session_rows} 条会话到 ${res.dir}`);
    } catch (e) {
      toast("导出失败：" + errorText(e));
    } finally {
      setBtnLoading(btn, false);
    }
  });
  $("backupBtn").addEventListener("click", async () => {
    if (!invoke) return;
    const btn = $("backupBtn");
    setBtnLoading(btn, true, "正在备份…");
    try {
      const res = await invoke("backup_data");
      if (res && res.cancelled) return;
      toast("已备份到 " + res.path);
    } catch (e) {
      toast("备份失败：" + errorText(e));
    } finally {
      setBtnLoading(btn, false);
    }
  });
  $("restoreBtn").addEventListener("click", async () => {
    if (!invoke) return;
    const btn = $("restoreBtn");
    setBtnLoading(btn, true, "正在恢复…");
    try {
      const res = await invoke("restore_data");
      if (res && res.cancelled) return;
    } catch (e) {
      toast("恢复失败：" + errorText(e));
    } finally {
      setBtnLoading(btn, false);
    }
  });

  $("ruleKind").addEventListener("change", () => {
    showFormError("ruleError", "");
    updateRuleValueControl();
  });
  $("saveRuleBtn").addEventListener("click", saveRule);
  $("rulesList").addEventListener("click", async (ev) => {
    const btn = ev.target.closest("[data-rule-id]");
    if (!btn) return;
    const id = Number(btn.dataset.ruleId);
    try {
      await invoke("delete_rule", { id });
      toast("规则已移除，立即生效");
      await loadManageData();
      refresh();
    } catch (e) {
      toast("删除失败：" + errorText(e));
    }
  });
  $("customCats").addEventListener("click", async (ev) => {
    const editBtn = ev.target.closest("[data-cat-edit]");
    if (editBtn) {
      const id = Number(editBtn.dataset.catEdit);
      const cat = state.manage.categories.find((c) => c.id === id);
      if (cat) {
        state.editingCatId = id;
        $("catName").value = cat.name;
        $("catColor").value = safeColor(cat.color);
        $("cancelCatBtn").classList.remove("hidden");
        $("saveCatBtn").textContent = "更新分类";
        $("catName").focus();
      }
      return;
    }
    const delBtn = ev.target.closest("[data-cat-del]");
    if (delBtn) {
      const id = Number(delBtn.dataset.catDel);
      const name = delBtn.dataset.catName || "";
      try {
        const ok = await invoke("confirm_action", {
          title: "删除分类",
          message: `删除分类「${name}」会同时删除引用它的分类规则，是否继续？`,
        });
        if (!ok) return;
        await invoke("delete_category", { id });
        toast("分类已删除");
        if (state.editingCatId === id) {
          state.editingCatId = null;
          $("catName").value = "";
          $("cancelCatBtn").classList.add("hidden");
          $("saveCatBtn").textContent = "保存分类";
        }
        await loadManageData();
        refresh();
      } catch (e) {
        toast("删除失败：" + errorText(e));
      }
    }
  });
  $("saveCatBtn").addEventListener("click", saveCategory);
  $("cancelCatBtn").addEventListener("click", () => {
    state.editingCatId = null;
    $("catName").value = "";
    $("cancelCatBtn").classList.add("hidden");
    $("saveCatBtn").textContent = "保存分类";
    showFormError("catError", "");
  });
  $("openDataDirBtn").addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("open_data_dir");
    } catch (e) {
      toast("无法打开目录");
    }
  });
}

function setRange(range) {
  if (!["today", "week", "month"].includes(range)) return;
  state.range = range;
  state.anchor = null;
  state.sel = null;
  state.detail = null;
  document.querySelectorAll("#rangeSeg button").forEach((b) => {
    const active = b.dataset.range === range;
    b.classList.toggle("active", active);
    b.setAttribute("aria-selected", active ? "true" : "false");
  });
  hideTooltip();
  refresh();
}

function goPage(delta) {
  const d = state.data;
  if (!d) return;
  if (delta < 0) {
    if (!d.can_prev || !d.prev_anchor) return;
    state.anchor = d.prev_anchor;
  } else {
    if (!d.can_next) return;
    state.anchor = d.next_anchor || null;
  }
  state.sel = null;
  hideTooltip();
  refresh();
}

function goCurrent() {
  state.anchor = null;
  state.sel = null;
  hideTooltip();
  refresh();
}

document.addEventListener("DOMContentLoaded", () => {
  $("rangeSeg").addEventListener("click", (ev) => {
    const btn = ev.target.closest("button[data-range]");
    if (!btn) return;
    setRange(btn.dataset.range);
  });
  $("prevBtn").addEventListener("click", () => goPage(-1));
  $("nextBtn").addEventListener("click", () => goPage(1));
  $("returnBtn").addEventListener("click", goCurrent);

  $("bars").addEventListener("click", (ev) => {
    const btn = ev.target.closest(".bar");
    if (!btn) return;
    const d = state.data;
    const index = Number(btn.dataset.index);
    const bucket = d && d.buckets && d.buckets[index];
    if (!bucket || bucket.future) return;
    hideTooltip();
    state.sel = state.sel === bucket.key ? null : bucket.key;
    refresh();
  });
  $("bars").addEventListener("mouseover", (ev) => {
    const btn = ev.target.closest(".bar");
    if (!btn) return;
    if (ev.relatedTarget && btn.contains(ev.relatedTarget)) return;
    showTooltip(Number(btn.dataset.index), btn);
  });
  $("bars").addEventListener("mouseout", (ev) => {
    const btn = ev.target.closest(".bar");
    if (!btn) return;
    if (ev.relatedTarget && btn.contains(ev.relatedTarget)) return;
    hideTooltip();
  });
  $("bars").addEventListener("focusin", (ev) => {
    const btn = ev.target.closest(".bar");
    if (btn) showTooltip(Number(btn.dataset.index), btn);
  });
  $("bars").addEventListener("focusout", hideTooltip);
  window.addEventListener("scroll", hideTooltip, { passive: true });

  $("pauseSwitch").addEventListener("click", () => {
    if (!invoke) return;
    const captureOn = $("pauseSwitch").getAttribute("aria-checked") === "true";
    togglePause(captureOn);
  });

  $("autostartSwitch").addEventListener("click", async () => {
    if (!invoke) return;
    const next = $("autostartSwitch").getAttribute("aria-checked") !== "true";
    try {
      await invoke("set_autostart", { enabled: next });
      await loadSettings();
      toast(next ? "已开启开机自启（仅写入一个启动项）" : "已关闭开机自启");
    } catch (e) {
      toast("操作失败：" + errorText(e).slice(0, 60));
      loadSettings();
    }
  });

  $("settingsBtn").addEventListener("click", () => {
    switchView(state.view === "settings" ? "panel" : "settings");
  });
  $("backBtn").addEventListener("click", () => switchView("panel"));
  document.querySelectorAll("#settingsNav .nav-item").forEach((btn) => {
    btn.addEventListener("click", () => setSettingsSection(btn.dataset.section));
  });
  document.querySelectorAll("[data-apps-tab]").forEach((btn) => {
    btn.addEventListener("click", () => setAppsTab(btn.dataset.appsTab));
  });
  bindSettingsEvents();

  let mainTimer = null;
  let sysTimer = null;
  let settingsTimer = null;

  const stopPolling = () => {
    clearInterval(mainTimer);
    clearInterval(sysTimer);
    clearInterval(settingsTimer);
    mainTimer = sysTimer = settingsTimer = null;
  };
  const startPolling = () => {
    stopPolling();
    mainTimer = setInterval(refresh, 5000);
    sysTimer = setInterval(refreshSystem, 2000);
    settingsTimer = setInterval(loadSettings, 30000);
  };
  const refreshNow = () => {
    loadSettings();
    refresh();
    refreshSystem();
  };

  setTimeout(() => {
    if (!state.loadedOnce && !document.hidden) $("panelView").classList.add("loading");
  }, 300);

  if (!document.hidden) {
    refreshNow();
    startPolling();
  }

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      stopPolling();
    } else {
      refreshNow();
      startPolling();
    }
  });
});
