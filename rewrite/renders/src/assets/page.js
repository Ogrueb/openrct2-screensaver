
(function () {
  const prev = window.PREVIOUS, latest = document.getElementById("latest");
  // Dark and light like the generator page (same setting, same browser storage)
  const theme = () => document.body.className = document.body.className.replace(/\b(dark|light)\b/g, "").trim() +
    (localStorage.getItem("rctss-theme") === "light" ? " light" : " dark");
  theme();
  document.getElementById("theme").addEventListener("click", () => {
    localStorage.setItem("rctss-theme", document.body.classList.contains("light") ? "dark" : "light"); theme();
  });
  // A click on a park's header brings the same park (by key) to the top of the other column
  const twin = (from, key) => {
    const other = from.closest(".pane").id === "latest" ? document.getElementById("previous") : latest;
    const sec = other && [...other.querySelectorAll("section.park")].find(s => s.dataset.key === key);
    if (!sec || !document.body.classList.contains("compare")) return;
    sec.scrollIntoView({ block: "start" });
    sec.classList.add("flash"); setTimeout(() => sec.classList.remove("flash"), 900);
  };
  document.addEventListener("click", e => {
    if (e.target.closest("a.edit")) return;
    const h = e.target.closest("section.park header"); if (h) twin(h, h.parentNode.dataset.key);
  });
  // Served by the settings page: each park of the latest set opens in its view-drawing page
  if (window.DRAW) latest.querySelectorAll("section.park").forEach(sec => {
    if (!sec.dataset.key) return;
    const a = document.createElement("a");
    a.className = "edit"; a.target = "_blank"; a.textContent = "Edit views ↗";
    a.title = "Draw this park's views and set its event views (the drawing page, on the last build)";
    a.href = window.DRAW + encodeURIComponent(sec.dataset.key);
    sec.querySelector("header").prepend(a);
  });
  if (!prev || !prev.parks) return;
  const esc = s => String(s).replace(/[&<>"]/g, c => ({"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;"})[c]);
  const HAND = ' <span class="hand">manual</span>', HANDV = '<span class="hand">manual</span>';
  const pane = document.createElement("div");
  pane.id = "previous"; pane.className = "pane";
  pane.innerHTML = '<div class="inner"><div class="panehead">Previous render · built ' + esc(prev.built || "?") + ' · rendered ' +
    esc(prev.rendered || "?") + '</div>' + prev.parks.map((p, i) =>
      '<section class="park" data-key="' + esc(p.key || "") + '"><header><h2>' + (i + 1) + '. ' + esc(p.name) + (p.handSet ? HAND : "") + '</h2><div class="info">' +
      esc(p.info || "") + '</div></header><div class="views">' + (p.total && p.total.file ? '<figure><div class="shot"><img loading="lazy" src="' +
      prev.base + p.total.file + '?t=' + prev.token + '" alt="">' + (p.total.overlay || "") + '</div><figcaption>' + esc(p.total.caption || "route") +
      '</figcaption></figure>' : "") + p.views.map((f, k) => f ? '<figure><div class="shot"><img loading="lazy" src="' + prev.base + f +
      '?t=' + prev.token + '" alt="">' + ((p.overlays || [])[k] || "") + ((p.manual || [])[k] ? HANDV : "") + '</div><figcaption>' + esc((p.captions || [])[k] || "view " + (k + 1)) + '</figcaption></figure>' : "").join("") +
      '</div></section>').join("") + '</div>';
  latest.parentNode.appendChild(pane);
  const box = document.createElement("label");
  box.id = "compare";
  box.innerHTML = '<input type="checkbox"> Compare with the previous render <span class="info">(' + esc(prev.rendered || "") + ')</span>';
  const bar = document.querySelector(".top");
  bar.insertBefore(box, bar.querySelector(".legend") || document.getElementById("theme"));
  box.style.display = "flex";
  const input = box.querySelector("input");
  input.checked = localStorage.getItem("rctss-compare") === "1";
  const apply = () => { document.body.classList.toggle("compare", input.checked); localStorage.setItem("rctss-compare", input.checked ? "1" : "0"); };
  input.addEventListener("change", apply);
  apply();
})();
