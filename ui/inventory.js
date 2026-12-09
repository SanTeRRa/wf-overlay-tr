// Relic envanteri: taranan relic'ler, beklenen değer, droplar ve warframe.market canlı fiyatları.
// app.js'teki invoke, listen, $, esc, message yardımcılarını kullanır.
const REF = ["Intact", "Exceptional", "Flawless", "Radiant"];
const RARITY = { Common: "Yaygın", Uncommon: "Orta", Rare: "Nadir" };
let inventory = null;
const openRows = new Set();
const liveCache = new Map();

async function loadInventory() {
  try {
    inventory = await invoke("inventory_get");
  } catch (e) {
    message($("inv-msg"), String(e), "err");
    return;
  }
  $("inv-path").textContent = `Kayıt dosyası: ${inventory.path}`;
  setScanning(inventory.scanning);
  renderInventory();
}

function setScanning(on) {
  $("inv-start").disabled = on;
  $("inv-stop").disabled = !on;
}

const rowKey = (r) => `${r.era}|${r.code}|${r.refinement}`;
const vaultTag = '<span class="tag">vault</span>';

function renderInventory() {
  if (!inventory) return;
  const v = inventory.view;
  const equipped = inventory.equipped ? ` · seçili relic: <b>${esc(inventory.equipped)}</b>` : "";
  $("inv-summary").innerHTML = v.rows.length
    ? `<b>${v.relic_count}</b> relic (${v.rows.length} çeşit) · hepsini açarsan beklenen <b>${Math.round(v.total_plat)}p</b> ve <b>${Math.round(v.total_ducats)}</b> ducat${equipped}`
    : `Henüz relic yok. Taramayı başlat.${equipped}`;
  const filter = $("inv-filter").value.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const rows = v.rows.filter((r) => {
    const text = `${r.era} ${r.code} ${r.refinement_name} ${r.rewards.map((x) => x.name).join(" ")}`.toLowerCase();
    return filter.every((f) => text.includes(f));
  });
  const order = {
    ev_plat: (r) => -r.ev_plat,
    total: (r) => -r.ev_plat * r.count,
    ev_ducats: (r) => -r.ev_ducats,
    count: (r) => -r.count,
    name: () => 0,
  }[$("inv-sort").value];
  const byName = (a, b) =>
    `${a.era}${a.code.padStart(4, "0")}`.localeCompare(`${b.era}${b.code.padStart(4, "0")}`) || a.refinement - b.refinement;
  rows.sort((a, b) => order(a) - order(b) || byName(a, b));

  const tbody = $("inv-table").querySelector("tbody");
  tbody.innerHTML = rows
    .map((r) => {
      const key = esc(rowKey(r));
      const main = `<tr class="relic">
        <td><b>${esc(r.era)} ${esc(r.code)}</b>${r.vaulted ? " " + vaultTag : ""}</td>
        <td class="ref-${r.refinement}">${r.refinement_name}</td>
        <td><input class="count" type="number" min="0" value="${r.count}" data-key="${key}"></td>
        <td class="plat">${r.ev_plat.toFixed(1)}p</td>
        <td class="duc">${r.ev_ducats.toFixed(0)}</td>
        <td>${r.best ? esc(r.best) : "—"}</td>
        <td><button class="ghost toggle" data-key="${key}">${openRows.has(rowKey(r)) ? "▲" : "▼"} droplar</button></td>
      </tr>`;
      return main + (openRows.has(rowKey(r)) ? dropsRow(r) : "");
    })
    .join("");

  tbody.querySelectorAll("button.toggle").forEach((b) =>
    b.addEventListener("click", () => {
      openRows.has(b.dataset.key) ? openRows.delete(b.dataset.key) : openRows.add(b.dataset.key);
      renderInventory();
    })
  );
  tbody.querySelectorAll("button.live").forEach((b) => b.addEventListener("click", () => fetchLive(b.dataset.era, b.dataset.code)));
  tbody.querySelectorAll("input.count").forEach((input) =>
    input.addEventListener("change", async () => {
      const [era, code, refinement] = input.dataset.key.split("|");
      try {
        await invoke("inventory_set", { era, code, refinement: Number(refinement), count: Math.max(0, Number(input.value) || 0) });
      } catch (e) {
        message($("inv-msg"), String(e), "err");
      }
    })
  );
}

function dropsRow(r) {
  const live = liveCache.get(`${r.era}|${r.code}`);
  const lines = r.rewards
    .map((d) => {
      const l = live && live.find((x) => x.name === d.name);
      const sell = l ? (l.live && l.live.sell != null ? `${l.live.sell}p` : "—") : "";
      const buy = l ? (l.live && l.live.buy != null ? `${l.live.buy}p` : "—") : "";
      const chance = Number.isInteger(d.chance) ? d.chance : d.chance.toFixed(2);
      return `<tr><td class="rarity-${d.rarity}">${esc(d.name)}</td><td>${RARITY[d.rarity]}</td><td>%${chance}</td>
        <td class="plat">${d.avg != null ? d.avg.toFixed(1) + "p" : "—"}</td><td class="plat">${sell}</td>
        <td class="plat">${buy}</td><td class="duc">${d.ducats || "—"}</td></tr>`;
    })
    .join("");
  return `<tr class="drops"><td colspan="7"><div class="drops"><table>
    <tr><th>Drop</th><th>Nadirlik</th><th>Şans (${REF[r.refinement]})</th><th>Ort. fiyat</th><th>Canlı satış</th><th>Canlı alış</th><th>Ducat</th></tr>
    ${lines}</table>
    <button class="ghost live" data-era="${esc(r.era)}" data-code="${esc(r.code)}">warframe.market canlı fiyatları getir</button>
    </div></td></tr>`;
}

async function fetchLive(era, code) {
  message($("inv-msg"), `${era} ${code} dropları için warframe.market sorgulanıyor…`);
  try {
    liveCache.set(`${era}|${code}`, await invoke("relic_live", { era, code }));
    message($("inv-msg"), "");
    renderInventory();
  } catch (e) {
    message($("inv-msg"), String(e), "err");
  }
}

$("inv-filter").addEventListener("input", renderInventory);
$("inv-sort").addEventListener("change", renderInventory);
$("inv-start").addEventListener("click", async () => {
  setScanning(true);
  message($("inv-msg"), "3 saniye içinde Warframe'e geç ve Inventory > Relics ekranını kaydır…");
  try {
    await invoke("inventory_start", { delayMs: 3000 });
  } catch (e) {
    setScanning(false);
    message($("inv-msg"), String(e), "err");
  }
});
$("inv-stop").addEventListener("click", () => invoke("inventory_stop"));
$("inv-clear").addEventListener("click", async () => {
  if (!confirm("Kayıtlı relic listesi silinsin mi?")) return;
  await invoke("inventory_clear");
});

listen("inventory-status", ({ payload }) => {
  setScanning(payload.active);
  message(
    $("inv-msg"),
    payload.active
      ? `Taranıyor: ${payload.kinds} çeşit, ${payload.total} relic görüldü. Kaydırmaya devam et, bitince ${payload.hotkey || "Durdur"}.`
      : `Tarama bitti: ${payload.kinds} çeşit kaydedildi.`,
    payload.active ? "" : "ok"
  );
});
listen("inventory-changed", loadInventory);
listen("inventory-error", (e) => {
  setScanning(false);
  message($("inv-msg"), String(e.payload), "err");
});
listen("relic-equipped", (e) => {
  if (inventory) {
    inventory.equipped = e.payload;
    renderInventory();
  }
});
listen("relic-consumed", (e) => message($("inv-msg"), `${e.payload.relic} açıldı: ${e.payload.before} → ${e.payload.after}`, "ok"));
