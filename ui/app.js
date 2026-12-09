const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const plat = (v) => (v == null ? "—" : `${Math.round(v * 10) / 10}p`);
const STATUS = { ingame: "oyunda", online: "çevrimiçi", offline: "çevrimdışı" };

function chip(el, ok, text) {
  el.textContent = text;
  el.className = `chip ${ok ? "ok" : "bad"}`;
}

function message(el, text, kind = "") {
  el.textContent = text;
  el.className = `msg ${kind}`;
}

async function refreshStatus() {
  const s = await invoke("get_status");
  chip($("chip-game"), s.warframe_running, `Warframe: ${s.warframe_running ? "açık" : "kapalı"}`);
  chip($("chip-log"), s.log_found, `EE.log: ${s.log_found ? "izleniyor" : "bulunamadı"}`);
  if (s.parts) {
    const at = new Date(s.prices_at * 1000).toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit" });
    chip($("chip-data"), true, `Veri: ${s.parts} ödül · fiyat ${at}`);
  } else {
    chip($("chip-data"), false, "Veri: yükleniyor…");
  }
  return s;
}

function fillSettings(settings) {
  const form = $("settings");
  for (const [key, value] of Object.entries(settings)) {
    const input = form.elements[key];
    if (!input) continue;
    if (input.type === "checkbox") input.checked = value;
    else input.value = value;
  }
  $("hotkey-label").textContent = settings.hotkey || "—";
  $("inv-hotkey-label").textContent = settings.inventory_hotkey || "—";
}

function renderRun(entry) {
  const time = new Date(entry.at * 1000).toLocaleTimeString("tr-TR");
  const rows = entry.cards
    .map((c) => {
      const price = c.sell != null ? `${c.sell}p` : plat(c.avg);
      return `<li class="${c.best ? "best" : ""}"><span>${esc(c.name)}${c.vaulted ? ' <span class="tag">vault</span>' : ""}</span>
        <span><span class="plat">${price}</span> · <span class="duc">${c.ducats}d</span></span></li>`;
    })
    .join("");
  return `<div class="run"><time>${time}</time><ul>${rows}</ul></div>`;
}

function renderHistory(list) {
  $("history").innerHTML = list.length ? list.map(renderRun).join("") : '<p class="muted">Henüz tarama yok.</p>';
}

let searchTimer;
$("search").addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(async () => {
    const query = $("search").value.trim();
    $("detail").innerHTML = "";
    if (query.length < 2) {
      $("results").innerHTML = "";
      return;
    }
    try {
      const parts = await invoke("search_parts", { query });
      $("results").innerHTML = parts
        .map((p, i) => `<button data-i="${i}"><span>${esc(p.name)}</span><span><span class="plat">${plat(p.avg)}</span> · <span class="duc">${p.ducats}d</span></span></button>`)
        .join("") || '<p class="muted">Sonuç yok.</p>';
      $("results").querySelectorAll("button").forEach((b) => b.addEventListener("click", () => showDetail(parts[b.dataset.i])));
    } catch (e) {
      $("results").innerHTML = `<p class="msg err">${esc(e)}</p>`;
    }
  }, 200);
});

async function showDetail(part) {
  const head = `<p><b>${esc(part.name)}</b> · ort. <span class="plat">${plat(part.avg)}</span> (bugün ${part.volume} satış) ·
    <span class="duc">${part.ducats} ducat</span>${part.vaulted ? ' · <span class="tag">vault</span>' : ""}</p>`;
  if (!part.slug) {
    $("detail").innerHTML = head + '<p class="muted">Bu ödül warframe.market\'te satılmıyor.</p>';
    return;
  }
  $("detail").innerHTML = head + '<p class="muted">Canlı ilanlar yükleniyor…</p>';
  try {
    const live = await invoke("live_price", { slug: part.slug });
    const rows = live.sellers
      .slice(0, 8)
      .map((o) => `<tr><td class="plat">${o.platinum}p</td><td>${o.quantity}</td><td>${esc(o.user)}</td>
        <td><span class="tag ${o.status}">${STATUS[o.status] || o.status}</span></td>
        <td><button class="ghost" data-w="${esc(o.user)}" data-p="${o.platinum}">/w kopyala</button></td></tr>`)
      .join("");
    $("detail").innerHTML = head +
      `<p>En düşük satış <span class="plat">${live.sell ?? "—"}p</span> · en yüksek alış <span class="plat">${live.buy ?? "—"}p</span></p>
       <table><tr><th>Fiyat</th><th>Adet</th><th>Satıcı</th><th>Durum</th><th></th></tr>${rows}</table>`;
    $("detail").querySelectorAll("button[data-w]").forEach((b) =>
      b.addEventListener("click", async () => {
        const text = `/w ${b.dataset.w} Hi! I want to buy: "${part.name}" for ${b.dataset.p} platinum. (warframe.market)`;
        await navigator.clipboard.writeText(text);
        b.textContent = "kopyalandı";
      })
    );
  } catch (e) {
    $("detail").innerHTML = head + `<p class="msg err">${esc(e)}</p>`;
  }
}

$("scan").addEventListener("click", async () => {
  $("scan").disabled = true;
  message($("scan-msg"), "3 saniye içinde Warframe'e geç…");
  try {
    const count = await invoke("scan_now", { delayMs: 3000 });
    message($("scan-msg"), `${count} ödül okundu.`, "ok");
  } catch (e) {
    message($("scan-msg"), String(e), "err");
  } finally {
    $("scan").disabled = false;
  }
});

$("refresh").addEventListener("click", async () => {
  message($("scan-msg"), "Veriler indiriliyor…");
  try {
    const n = await invoke("refresh_data");
    message($("scan-msg"), `${n} ödül güncellendi.`, "ok");
  } catch (e) {
    message($("scan-msg"), String(e), "err");
  }
  refreshStatus();
});

$("hide").addEventListener("click", () => invoke("hide_overlay"));

$("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const f = event.target.elements;
  const settings = {
    ui_scale: Math.max(0, Number(f.ui_scale.value) || 0),
    hotkey: f.hotkey.value.trim(),
    inventory_hotkey: f.inventory_hotkey.value.trim(),
    show_seconds: Number(f.show_seconds.value) || 15,
    auto_scan: f.auto_scan.checked,
    live_prices: f.live_prices.checked,
    auto_consume: f.auto_consume.checked,
    debug_capture: f.debug_capture.checked,
  };
  try {
    await invoke("save_settings", { settings });
    $("hotkey-label").textContent = settings.hotkey || "—";
    $("inv-hotkey-label").textContent = settings.inventory_hotkey || "—";
    message($("settings-msg"), "Kaydedildi.", "ok");
  } catch (e) {
    message($("settings-msg"), String(e), "err");
  }
});

listen("scan-result", async () => renderHistory(await invoke("get_history")));
listen("scan-error", (e) => message($("scan-msg"), String(e.payload), "err"));
listen("data-loaded", refreshStatus);
listen("data-error", (e) => chip($("chip-data"), false, `Veri hatası: ${e.payload}`));
listen("log-status", refreshStatus);

(async () => {
  const s = await refreshStatus();
  fillSettings(s.settings);
  $("game-scale").textContent = `EE.cfg: %${Math.round(s.game_ui_scale * 100)}`;
  loadInventory();
  $("paths").textContent = `EE.log: ${s.log_path ?? "—"} · önbellek / hata ayıklama: ${s.cache_dir}`;
  renderHistory(await invoke("get_history"));
  setInterval(refreshStatus, 5000);
})();
