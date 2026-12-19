// fredhub UI redesign mockups: builds the shared shell (sidebar, phone top bar and tab bar) around <main>.
// <body data-page="live" data-down="hot">: data-down lists sources shown as not live. ?theme=dark switches the theme.
(function () {
  const q = new URLSearchParams(location.search);
  if (q.get("theme")) document.documentElement.dataset.theme = q.get("theme");
  const b = document.body, page = b.dataset.page, down = (b.dataset.down || "").split(",").filter(Boolean);
  const I = {
    live: '<circle cx="12" cy="12" r="2.5"/><path d="M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M4.6 4.6a10.4 10.4 0 0 0 0 14.8M19.4 4.6a10.4 10.4 0 0 1 0 14.8"/>',
    trains: '<rect x="6" y="3" width="12" height="14" rx="3"/><path d="M6 11h12M9 21l1.5-4M15 21l-1.5-4M9.5 14h.01M14.5 14h.01"/>',
    equip: '<path d="M3 15h18v-4l-3-4H8v4H3z"/><circle cx="7" cy="17.5" r="1.8"/><circle cx="17" cy="17.5" r="1.8"/><path d="M12 7v4"/>',
    ways: '<rect x="9" y="2.5" width="6" height="11" rx="3"/><circle cx="12" cy="6" r="1"/><circle cx="12" cy="10" r="1"/><path d="M12 13.5V21M8 21h8"/>',
    itc: '<path d="M12 21V11M8.5 21 12 11l3.5 10M7 7.5a7 7 0 0 1 10 0M4.5 5a10.5 10.5 0 0 1 15 0"/>',
    dec: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10v4M10 9v6M13 11v2M17 10h1"/>',
    raw: '<path d="M8 6 3 12l5 6M16 6l5 6-5 6M14 4l-4 16"/>',
    more: '<circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/>',
  };
  const ico = (k) => `<svg viewBox="0 0 24 24">${I[k]}</svg>`;
  const NAV = [
    ["Trains", [["live", "Live", "live.html", "live"], ["trains", "Trains", "trains.html", "trains", "41"], ["equip", "Equipment", "equipment.html", "equip"]]],
    ["Railroad", [["ways", "Waysides", "waysides.html", "ways", "52"], ["itc", "ITC network", "itc.html", "itc"]]],
    ["Receiver", [["dec", "Decoders", "decoders.html", "dec", "7"], ["raw", "Raw data", "raw.html", "raw"]]],
  ];
  const cur = { train: "trains", "live-table": "live" }[page] || page;
  const srcs = ["eot", "hot", "dpu", "itc"].map((s) => `<span class="src ${down.includes(s) ? "down" : ""}">${s.toUpperCase()}</span>`).join("");
  const full = !["eot", "hot", "itc"].some((s) => down.includes(s));
  const side = `<aside class="side">
    <div class="brand">fred<span>hub</span><small>v0.12</small></div>
    <nav class="nav">${NAV.map(([g, items]) => `<div class="grp">${g}</div>` + items.map(([k, label, href, i, n]) =>
      `<a href="${href}" class="${k === cur ? "on" : ""}">${ico(i)}${label}${k === "live" ? '<span class="live-dot"></span>' : n ? `<span class="n">${n}</span>` : ""}</a>`).join("")).join("")}</nav>
    <div class="foot">
      <div class="srcs" title="Decoders that sent stats in the last 5 minutes">${srcs}</div>
      <div class="mode">${full ? "<b>Full view</b> · all decoders live" : `<b>Table view</b> · ${down.map((s) => s.toUpperCase()).join(", ")} not live`}</div>
      <div class="conn">live · 14:32:07 PST</div>
      <span class="seg"><button class="on">auto</button><button>light</button><button>dark</button></span>
    </div></aside>`;
  const mob = `<div class="mob-top"><div class="brand">fred<span>hub</span></div><div class="srcs">${srcs}</div></div>`;
  const tabs = [["live", "Live", "live.html", "live"], ["trains", "Trains", "trains.html", "trains"], ["equip", "Equipment", "equipment.html", "equip"],
    ["ways", "Waysides", "waysides.html", "ways"], ["more", "More", "itc.html", "more"]];
  const tabbar = `<nav class="tabbar">${tabs.map(([k, l, h, i]) => `<a href="${h}" class="${k === cur || (k === "more" && ["itc", "dec", "raw"].includes(cur)) ? "on" : ""}">${ico(i)}${l}</a>`).join("")}</nav>`;
  const main = document.querySelector("main");
  const app = document.createElement("div");
  app.className = "app";
  app.innerHTML = side;
  main.replaceWith(app);
  app.appendChild(main);
  document.body.insertAdjacentHTML("afterbegin", mob);
  document.body.insertAdjacentHTML("beforeend", tabbar);
})();
