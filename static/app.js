"use strict";
const $ = s => document.querySelector(s);

// Todo el texto del usuario entra como nodo de texto, nunca como HTML.
function el(tag, props = {}, ...children) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith("on")) n.addEventListener(k.slice(2), v);
    else if (k in n && k !== "list") n[k] = v;
    else n.setAttribute(k, v);
  }
  n.append(...children.flat().filter(c => c !== null && c !== undefined && c !== false));
  return n;
}
function svg(tag, attrs = {}, ...children) {
  const n = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  n.append(...children);
  return n;
}

let toastTimer;
function toast(msg, ms = 5000) {
  const t = $("#toast");
  t.textContent = msg;
  t.style.display = "block";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.style.display = "none"), ms);
}

async function api(path, method = "GET", body) {
  const opts = { method, headers: { "X-Arbol": "1" } };
  if (body instanceof FormData) opts.body = body;
  else if (body) { opts.body = JSON.stringify(body); opts.headers["Content-Type"] = "application/json"; }
  const res = await fetch("/api" + path, opts);
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    if (res.status === 401 && path !== "/login") showAuth();
    throw new Error(data.error || "Error " + res.status);
  }
  return data;
}
const run = fn => async (...args) => {
  try { await fn(...args); } catch (e) {
    const box = $("#dialog[open] .error");
    if (box) box.textContent = e.message; else toast(e.message);
  }
};

function field(label, name, value = "", props = {}) {
  return el("label", {}, label, el("input", { name, value, ...props }));
}
function select(name, options, value) {
  const s = el("select", { name }, options.map(([v, t]) => el("option", { value: v }, t)));
  s.value = String(value ?? "");
  return s;
}
function openDialog(title, fields, onSave) {
  const d = $("#dialog");
  const form = el("form", { onsubmit: run(async e => { e.preventDefault(); await onSave(form); d.close(); }) },
    el("h2", {}, title), fields, el("p", { className: "alert error" }),
    el("div", { className: "row" }, el("button", { className: "primary" }, "Guardar"),
      el("button", { type: "button", onclick: () => d.close() }, "Cancelar")));
  d.replaceChildren(form);
  d.showModal();
}

// ------------------------------------------------------------ acceso

function showAuth(registering = false) {
  $("#dialog").close();
  $("#bar").replaceChildren(el("h1", {}, "Árbol genealógico"));
  const form = el("form", { className: "box", onsubmit: run(async e => {
      e.preventDefault();
      await api(registering ? "/register" : "/login", "POST", Object.fromEntries(new FormData(form)));
      await showTrees();
    }) },
    el("h2", {}, registering ? "Crear cuenta" : "Iniciar sesión"),
    field("Correo electrónico", "email", "", { type: "email", required: true, autocomplete: "email" }),
    field("Contraseña" + (registering ? " (mínimo 8 caracteres)" : ""), "password", "",
      { type: "password", required: true, minLength: registering ? 8 : 1, autocomplete: registering ? "new-password" : "current-password" }),
    el("div", { className: "row" }, el("button", { className: "primary" }, registering ? "Registrarme" : "Entrar"),
      el("button", { type: "button", onclick: () => showAuth(!registering) }, registering ? "Ya tengo cuenta" : "Crear una cuenta")));
  $("#app").replaceChildren(form);
}

async function logout() { await api("/logout", "POST"); showAuth(); }

async function showTrees() {
  const trees = await api("/trees");
  $("#bar").replaceChildren(el("h1", {}, "Mis árboles"), el("span", { className: "grow" }), el("button", { onclick: run(logout) }, "Salir"));
  const create = el("form", { className: "row", onsubmit: run(async e => {
      e.preventDefault();
      const { id } = await api("/trees", "POST", { name: create.elements.name.value });
      await showTree(id);
    }) },
    el("input", { name: "name", placeholder: "Nombre del árbol (p. ej. Familia García)", required: true, className: "grow" }),
    el("button", { className: "primary" }, "Crear"));
  const imp = el("form", { className: "row", onsubmit: run(async e => {
      e.preventDefault();
      const r = await api("/import", "POST", new FormData(imp));
      await showTree(r.id);
      toast([`Importadas ${r.persons} personas y ${r.files} archivos.`, ...r.warnings].join("\n"), 15000);
    }) },
    el("input", { type: "file", name: "file", accept: ".ged,.zip", required: true, className: "grow" }),
    el("button", {}, "Importar"));
  $("#app").replaceChildren(el("div", { className: "box" },
    el("ul", { className: "trees" }, trees.length
      ? trees.map(t => el("li", {}, el("a", { href: "#", onclick: run(async e => { e.preventDefault(); await showTree(t.id); }) }, t.name),
          el("span", { className: "muted" }, t.persons === 1 ? "1 persona" : `${t.persons} personas`)))
      : el("li", { className: "muted" }, "Todavía no tienes árboles.")),
    el("h3", {}, "Nuevo árbol"), create,
    el("h3", {}, "Importar GEDCOM (.ged) o ZIP con imágenes"), imp));
}

// ------------------------------------------------------------ árbol

let tree, selected = null, zoom = 1, viewMode = "graph", listSort = "name", geocodingPlaces = false;
const placeGeocodes = new Map();
const geocodeConsent = new Map();
const byId = id => tree.persons.find(p => p.id === id);
const fullName = p => `${p.given_name} ${p.surname}`.trim();
const lifespan = p => [p.birth_text && "n. " + p.birth_text, p.death_text ? "† " + p.death_text : p.deceased && "†"].filter(Boolean).join("  ");
const collator = new Intl.Collator("es", { sensitivity: "base", numeric: true });
const personOptions = exclude => tree.persons.filter(p => p.id !== exclude)
  .map(p => [p.id, fullName(p) + (p.birth_text ? ` (${p.birth_text})` : "")])
  .sort((a, b) => a[1].localeCompare(b[1], "es"));

async function showTree(id) {
  if (tree?.id !== id) { selected = null; zoom = 1; viewMode = "graph"; listSort = "name"; }
  tree = await api("/trees/" + id);
  if (!byId(selected)) selected = null;
  const exportLink = (format, text) => el("a", { className: "button", href: `/api/trees/${id}/export?format=${format}`, download: "" }, text);
  $("#bar").replaceChildren(
    el("button", { onclick: run(showTrees) }, "← Árboles"), el("h1", {}, tree.name), el("span", { className: "grow" }),
    el("button", { className: "primary", onclick: () => personDialog() }, "+ Persona"),
    el("button", { onclick: () => unionDialog() }, "+ Pareja"),
    el("button", { "data-view": "graph", className: viewMode === "graph" ? "primary" : "", onclick: () => setView("graph") }, "Árbol"),
    el("button", { "data-view": "list", className: viewMode === "list" ? "primary" : "", onclick: () => setView("list") }, "Lista"),
    exportLink("ged", "Exportar GEDCOM"), exportLink("zip", "Exportar ZIP"),
    el("button", { onclick: () => openDialog("Cambiar nombre", field("Nombre", "name", tree.name, { required: true }), async f => {
      await api("/trees/" + id, "PUT", { name: f.elements.name.value });
      await showTree(id);
    }) }, "Renombrar"),
    el("button", { className: "danger", onclick: run(async () => {
      if (!confirm(`¿Borrar "${tree.name}" con todas sus personas y archivos? No se puede deshacer.`)) return;
      await api("/trees/" + id, "DELETE");
      tree = null;
      await showTrees();
    }) }, "Borrar árbol"),
    el("button", { onclick: run(logout) }, "Salir"));
  render();
}
const reload = () => showTree(tree.id);

function setView(mode) {
  viewMode = mode;
  for (const button of $("#bar").querySelectorAll("[data-view]")) {
    button.className = button.dataset.view === mode ? "primary" : "";
  }
  render();
}

function personEvents(person) {
  return [
    { label: "Nacimiento", date: person.birth_text, rawDate: person.birth_date, place: person.birth_place },
    ...tree.unions
      .filter(u => u.partner_a === person.id || u.partner_b === person.id)
      .map(u => ({ label: "Matrimonio", date: u.marriage_text, rawDate: u.marriage_date, place: u.marriage_place })),
    { label: "Defunción", date: person.death_text, rawDate: person.death_date, place: person.death_place },
  ].filter(event => event.date || event.place);
}

function eventDateKey(value) {
  if (!value) return null;
  const text = value.toUpperCase();
  const months = { JAN: 1, FEB: 2, MAR: 3, APR: 4, MAY: 5, JUN: 6, JUL: 7, AUG: 8, SEP: 9, OCT: 10, NOV: 11, DEC: 12 };
  const full = text.match(/\b(\d{1,2})\s+(JAN|FEB|MAR|APR|MAY|JUN|JUL|AUG|SEP|OCT|NOV|DEC)\s+(\d{3,4})\b/);
  if (full) return Number(full[3]) * 10000 + months[full[2]] * 100 + Number(full[1]);
  const partial = text.match(/\b(JAN|FEB|MAR|APR|MAY|JUN|JUL|AUG|SEP|OCT|NOV|DEC)\s+(\d{3,4})\b/);
  if (partial) return Number(partial[2]) * 10000 + months[partial[1]] * 100;
  const year = text.match(/\b\d{3,4}\b/);
  return year ? Number(year[0]) * 10000 : null;
}

function sortDate(person) {
  return personEvents(person).map(event => eventDateKey(event.rawDate)).find(Number.isFinite) ?? null;
}

const normalizedPlaceKey = place => place.trim().replace(/\s+/g, " ").toLowerCase();
const placesForTree = () => [...new Set(tree.persons.flatMap(personEvents)
  .map(event => event.place.trim()).filter(Boolean))];

async function geocodePlaces(places) {
  const missing = [...new Map(places
    .filter(place => !placeGeocodes.has(normalizedPlaceKey(place)))
    .map(place => [normalizedPlaceKey(place), place])).values()];
  const status = $("#geocode-status");
  for (const [index, place] of missing.entries()) {
    if (status) status.textContent = `Localizando lugares (${index + 1}/${missing.length})…`;
    const result = await api(`/geocode?place=${encodeURIComponent(place)}`);
    placeGeocodes.set(normalizedPlaceKey(place), result);
  }
}

function firstEvent(person) {
  return personEvents(person).find(event => event.place.trim());
}

function firstLocatedEvent(person) {
  return personEvents(person).find(event => {
    const geo = locationFor(event);
    return geo?.city || geo?.display_name;
  }) || firstEvent(person);
}

function locationFor(event) {
  return event && placeGeocodes.get(normalizedPlaceKey(event.place));
}

function sortPeople(people) {
  return [...people].sort((a, b) => {
    if (listSort === "date") {
      const aDate = sortDate(a), bDate = sortDate(b);
      if (aDate !== bDate) return (aDate ?? Infinity) - (bDate ?? Infinity);
    } else if (listSort === "city") {
      const aEvent = firstLocatedEvent(a), bEvent = firstLocatedEvent(b);
      const aGeo = locationFor(aEvent), bGeo = locationFor(bEvent);
      const aCity = aGeo?.city || aGeo?.display_name || aEvent?.place || "";
      const bCity = bGeo?.city || bGeo?.display_name || bEvent?.place || "";
      const byCity = collator.compare(aCity, bCity);
      if (byCity) return byCity;
    } else if (listSort === "geography") {
      const aGeo = locationFor(personEvents(a).find(event => {
        const geo = locationFor(event);
        return Number.isFinite(geo?.latitude) && Number.isFinite(geo?.longitude);
      }));
      const bGeo = locationFor(personEvents(b).find(event => {
        const geo = locationFor(event);
        return Number.isFinite(geo?.latitude) && Number.isFinite(geo?.longitude);
      }));
      const aKnown = Number.isFinite(aGeo?.latitude) && Number.isFinite(aGeo?.longitude);
      const bKnown = Number.isFinite(bGeo?.latitude) && Number.isFinite(bGeo?.longitude);
      if (aKnown !== bKnown) return aKnown ? -1 : 1;
      if (aKnown) {
        const byLatitude = aGeo.latitude - bGeo.latitude;
        if (byLatitude) return byLatitude;
        const byLongitude = aGeo.longitude - bGeo.longitude;
        if (byLongitude) return byLongitude;
      }
    }
    return collator.compare(fullName(a), fullName(b)) || a.id - b.id;
  });
}

function renderList() {
  const sort = select("sort", [
    ["name", "Alfabético"],
    ["date", "Fecha (nacimiento; si falta, matrimonio o defunción)"],
    ["city", "Ciudad"],
    ["geography", "Geografía (sur → norte; oeste → este)"],
  ], listSort);
  sort.disabled = geocodingPlaces;
  sort.onchange = run(async event => {
    const previous = listSort, next = sort.value;
    const places = ["city", "geography"].includes(next) ? placesForTree() : [];
    const consented = geocodeConsent.get(tree.id) || new Set();
    const newPlaces = places.filter(place =>
      !placeGeocodes.has(normalizedPlaceKey(place)) && !consented.has(normalizedPlaceKey(place)));
    if (newPlaces.length) {
      if (!confirm(`Se podrán consultar ${newPlaces.length} textos de lugar de nacimiento, matrimonio o defunción en Nominatim/OpenStreetMap. Solo se enviarán esos campos, no nombres ni IDs del árbol; comprueba que los textos no incluyan datos personales. ¿Continuar?`)) {
        sort.value = previous;
        return;
      }
      newPlaces.forEach(place => consented.add(normalizedPlaceKey(place)));
      geocodeConsent.set(tree.id, consented);
    }
    listSort = next;
    geocodingPlaces = true;
    render();
    try {
      if (places.length) await geocodePlaces(places);
    } catch (error) {
      listSort = previous;
      geocodingPlaces = false;
      render();
      throw error;
    }
    geocodingPlaces = false;
    render();
  });

  const people = sortPeople(tree.persons);
  const rows = people.map(person => {
    const events = personEvents(person);
    return el("li", { className: "person-row" },
      el("div", { className: "person-summary" },
        el("button", { className: "person-name", onclick: () => choose(person.id) }, fullName(person)),
        el("div", { className: "muted" }, lifespan(person) || "Sin fechas")),
      el("ul", { className: "person-events" }, events.length
        ? events.map(event => {
            const geo = locationFor(event);
            return el("li", {},
              el("strong", {}, event.label),
              event.date && el("span", {}, event.date),
              event.place && el("span", { className: "event-place", title: geo?.display_name || event.place }, event.place),
              geo?.city && geo.city !== event.place && el("span", { className: "muted" }, `Ciudad: ${geo.city}`));
          })
        : el("li", { className: "muted" }, "Sin datos de nacimiento, matrimonio o defunción")));
  });
  return el("section", { className: "tree-list-view" },
    el("div", { className: "list-toolbar" },
      el("label", {}, "Ordenar por", sort),
      el("span", { id: "geocode-status", className: "muted", role: "status", "aria-live": "polite" })),
    el("p", { className: "muted list-hint" }, "Cada persona se ordena por su primer lugar disponible: nacimiento, matrimonio y, por último, defunción."),
    el("ul", { className: "person-list list-scroll" }, rows.length
      ? rows
      : el("li", { className: "muted" }, "El árbol está vacío. Empieza con «+ Persona».")),
    el("p", { className: "map-attribution" },
      "Geocodificación: ",
      el("a", { href: "https://www.openstreetmap.org/copyright", target: "_blank", rel: "noopener noreferrer" }, "© colaboradores de OpenStreetMap"),
      " · ",
      el("a", { href: "https://operations.osmfoundation.org/policies/nominatim/", target: "_blank", rel: "noopener noreferrer" }, "Nominatim")));
}

function render() {
  const currentScroll = viewMode === "graph" ? $(".canvas") : $(".list-scroll");
  const scroll = currentScroll && [currentScroll.scrollLeft, currentScroll.scrollTop];
  let mainView;
  if (viewMode === "list") {
    mainView = renderList();
  } else {
    const canvas = el("div", { className: "canvas" });
    if (tree.persons.length) {
      canvas.append(drawGraph());
      const setZoom = f => { zoom = Math.min(2, Math.max(0.3, zoom * f)); render(); };
      canvas.append(el("div", { className: "zoom" }, el("button", { onclick: () => setZoom(1.25), title: "Acercar" }, "+"),
        el("button", { onclick: () => setZoom(0.8), title: "Alejar" }, "−")));
    } else {
      canvas.append(el("div", { className: "box" }, "El árbol está vacío. Empieza con «+ Persona»."));
    }
    mainView = canvas;
  }
  $("#app").replaceChildren(el("div", { className: "editor" }, mainView, sidePanel()));
  const nextScroll = viewMode === "graph" ? $(".canvas") : $(".list-scroll");
  if (scroll && nextScroll) [nextScroll.scrollLeft, nextScroll.scrollTop] = scroll;
}
function choose(id) { selected = id; render(); }

// Coloca el grafo por generaciones. Cada persona se dibuja una sola vez.
function layout() {
  const ids = tree.persons.map(p => p.id);
  // Las parejas van a la misma altura salvo que eso sea imposible (p. ej. padre e hija).
  const group = new Map(ids.map(i => [i, i]));
  const find = i => group.get(i) === i ? i : find(group.get(i));
  const reaches = (from, to) => {
    const seen = new Set(), stack = [from];
    while (stack.length) {
      const g = stack.pop();
      for (const l of tree.links) {
        if (find(l.parent_id) !== g) continue;
        const c = find(l.child_id);
        if (c === to) return true;
        if (!seen.has(c)) { seen.add(c); stack.push(c); }
      }
    }
    return false;
  };
  for (const u of tree.unions) {
    const a = find(u.partner_a), b = find(u.partner_b);
    if (a !== b && !reaches(a, b) && !reaches(b, a)) group.set(b, a);
  }
  const gen = new Map(ids.map(i => [find(i), 0]));
  for (let changed = true, n = 0; changed && n <= ids.length; n++) {
    changed = false;
    for (const l of tree.links) {
      const p = find(l.parent_id), c = find(l.child_id);
      if (gen.get(c) <= gen.get(p)) { gen.set(c, gen.get(p) + 1); changed = true; }
    }
  }
  // Los grupos sin progenitores bajan hasta quedar justo encima de sus hijos.
  for (const g of gen.keys()) {
    if (tree.links.some(l => find(l.child_id) === g)) continue;
    const kids = tree.links.filter(l => find(l.parent_id) === g).map(l => gen.get(find(l.child_id)));
    if (kids.length) gen.set(g, Math.min(...kids) - 1);
  }

  const layers = [];
  for (const i of ids) (layers[gen.get(find(i))] ||= []).push(i);
  const rows = layers.filter(Boolean);

  const near = new Map(ids.map(i => [i, []]));
  for (const l of tree.links) { near.get(l.parent_id).push(l.child_id); near.get(l.child_id).push(l.parent_id); }
  const x = new Map();
  const W = 210;
  rows.forEach(r => r.forEach((i, k) => x.set(i, k * W)));
  const mean = a => a.reduce((s, v) => s + v, 0) / a.length;
  for (let pass = 0; pass < 8; pass++) {
    const order = pass % 2 ? [...rows].reverse() : rows;
    for (const row of order) {
      // Bloques: las parejas permanecen juntas.
      const blocks = new Map();
      for (const i of row) (blocks.get(find(i)) || blocks.set(find(i), []).get(find(i))).push(i);
      const list = [...blocks.values()].map(members => {
        const targets = members.flatMap(i => near.get(i).map(n => x.get(n)));
        return { members, want: targets.length ? mean(targets) : mean(members.map(i => x.get(i))) };
      }).sort((a, b) => a.want - b.want);
      let next = -Infinity;
      for (const b of list) {
        const start = Math.max(next, b.want - (b.members.length - 1) * W / 2);
        b.members.forEach((i, k) => x.set(i, start + k * W));
        next = start + b.members.length * W;
      }
      // Recentra la fila para que no se vaya desplazando hacia la derecha.
      const shift = mean(list.map(b => b.want - mean(b.members.map(i => x.get(i)))));
      for (const i of row) x.set(i, x.get(i) + shift);
    }
  }
  const min = Math.min(...x.values());
  const pos = new Map();
  rows.forEach((r, k) => r.forEach(i => pos.set(i, { x: x.get(i) - min + 30, y: k * 150 + 45 })));
  return pos;
}

function drawGraph() {
  const pos = layout(), W = 170, H = 64;
  const width = Math.max(...[...pos.values()].map(p => p.x)) + W + 60;
  const height = Math.max(...[...pos.values()].map(p => p.y)) + H + 60;
  const root = svg("svg", { width: width * zoom, height: height * zoom, viewBox: `0 0 ${width} ${height}` });

  // Filiación: los progenitores de cada hijo confluyen en un punto.
  const families = new Map();
  for (const l of tree.links) {
    const parents = tree.links.filter(o => o.child_id === l.child_id && o.kind === l.kind).map(o => o.parent_id).sort((a, b) => a - b);
    const key = l.kind + ":" + parents;
    const f = families.get(key) || families.set(key, { kind: l.kind, parents, children: new Set() }).get(key);
    f.children.add(l.child_id);
  }
  const colors = ["#7a857e", "#4d7ea8", "#8a6bb0", "#a77b2d", "#3f8f7a", "#a85a7b"];
  [...families.values()].forEach((f, n) => {
    const ps = f.parents.map(i => pos.get(i)), cs = [...f.children].map(i => pos.get(i));
    const jx = ps.reduce((s, p) => s + p.x + W / 2, 0) / ps.length;
    const jy = Math.max(...ps.map(p => p.y)) + H + 22 + (n % 5) * 8;
    const draw = d => root.append(svg("path", { d, class: "edge " + (f.kind === "adopted" ? "adopted" : ""), style: `stroke:${colors[n % colors.length]}` }));
    for (const p of ps) draw(`M${p.x + W / 2} ${p.y + H} C${p.x + W / 2} ${jy},${p.x + W / 2} ${jy},${jx} ${jy}`);
    for (const c of cs) draw(`M${jx} ${jy} C${c.x + W / 2} ${jy},${c.x + W / 2} ${jy},${c.x + W / 2} ${c.y}`);
  });

  // Parejas: línea doble si hay consanguinidad (convención genealógica).
  for (const u of tree.unions) {
    let a = pos.get(u.partner_a), b = pos.get(u.partner_b);
    if (a.x > b.x) [a, b] = [b, a];
    let d;
    if (a.y === b.y && b.x - a.x <= 215) d = `M${a.x + W} ${a.y + H / 2} L${b.x} ${b.y + H / 2}`;
    else if (a.y === b.y) d = `M${a.x + W / 2} ${a.y} C${a.x + W / 2} ${a.y - 45},${b.x + W / 2} ${b.y - 45},${b.x + W / 2} ${b.y}`;
    else {
      const side = Math.max(a.x, b.x) + W;
      d = `M${a.x + W} ${a.y + H / 2} C${side + 45} ${a.y + H / 2},${side + 45} ${b.y + H / 2},${b.x + W} ${b.y + H / 2}`;
    }
    const color = u.kinship ? "#b0472f" : "#2f6b4f";
    const title = (u.married ? "Matrimonio " + u.marriage_text : "Pareja") + (u.kinship ? ` · consanguíneos: ${u.kinship}` : "");
    root.append(svg("path", { d, fill: "none", stroke: color, "stroke-width": u.kinship ? 7 : 2.5 }, svg("title", {}, title)));
    if (u.kinship) root.append(svg("path", { d, fill: "none", stroke: "#f6f4ef", "stroke-width": 3 }));
  }

  for (const p of tree.persons) {
    const { x, y } = pos.get(p.id);
    const g = svg("g", { class: "node" + (p.id === selected ? " selected" : ""), transform: `translate(${x} ${y})`, tabindex: 0, role: "button" });
    g.append(svg("rect", { width: W, height: H, rx: 8, fill: `var(--${p.sex.toLowerCase()})` }));
    const photo = tree.media.find(m => m.person_id === p.id && m.kind === "photo" && m.mime.startsWith("image/"));
    const left = photo ? 52 : 10;
    if (photo) g.append(svg("image", { href: "/api/media/" + photo.id, x: 6, y: 12, width: 40, height: 40, preserveAspectRatio: "xMidYMid slice" }));
    const fit = (t, max) => t.length > max ? t.slice(0, max - 1) + "…" : t;
    const max = photo ? 16 : 22;
    const line = (text, ly, cls = "") => g.append(svg("text", { x: left, y: ly, class: cls }, text));
    line(fit(p.given_name, max), 20);
    line(fit(p.surname, max), 36);
    line(fit(lifespan(p), photo ? 20 : 28), 54, "small");
    if (p.inbreeding > 0) g.append(svg("circle", { cx: W - 9, cy: 9, r: 5, fill: "#b0472f" }, svg("title", {}, "Sus progenitores son consanguíneos")));
    g.append(svg("title", {}, fullName(p)));
    g.addEventListener("click", () => choose(p.id));
    g.addEventListener("keydown", e => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), choose(p.id)));
    root.append(g);
  }
  const addButton = (x, y, title, action) => {
    const button = svg("g", { class: "node-action", transform: `translate(${x} ${y})`, tabindex: 0, role: "button", "aria-label": title });
    button.append(svg("title", {}, title), svg("circle", { r: 11 }), svg("text", { y: 5, "text-anchor": "middle" }, "+"));
    const activate = e => { e.preventDefault(); e.stopPropagation(); action(); };
    button.addEventListener("click", activate);
    button.addEventListener("keydown", e => {
      if (e.key === "Enter" || e.key === " ") activate(e);
    });
    root.append(button);
  };
  for (const p of tree.persons) {
    const { x, y } = pos.get(p.id);
    addButton(x + W / 2, y - 10, `Crear progenitor/a de ${fullName(p)}`,
      () => personDialog(null, null, { type: "parent", person_id: p.id }));
    addButton(x + W + 10, y + H / 2, `Crear pareja de ${fullName(p)}`,
      () => personDialog(null, null, { type: "partner", person_id: p.id }));
    addButton(x + W / 2, y + H + 10, `Crear hijo/a de ${fullName(p)}`,
      () => personDialog(null, p.id));
  }
  return root;
}

// ------------------------------------------------------------ panel lateral

const KINDS = { photo: "Fotografía", birth_cert: "Partida de nacimiento", marriage_cert: "Partida de matrimonio", death_cert: "Partida de defunción", other: "Otro documento" };

function filesBlock(target, id, defaultKind) {
  const own = tree.media.filter(m => m[target] === id);
  const kinds = target === "union_id" ? ["marriage_cert", "photo", "other"] : ["photo", "birth_cert", "death_cert", "other"];
  const form = el("form", { onsubmit: run(async e => {
      e.preventDefault();
      const data = new FormData(form);
      data.append(target, id);
      await api(`/trees/${tree.id}/media`, "POST", data);
      await reload();
    }) },
    el("label", {}, "Tipo", select("kind", kinds.map(k => [k, KINDS[k]]), defaultKind)),
    el("label", {}, "Título (opcional)", el("input", { name: "title", maxLength: 255 })),
    el("div", { className: "row" }, el("input", { type: "file", name: "file", required: true, accept: "image/jpeg,image/png,image/gif,image/webp,application/pdf", className: "grow" }),
      el("button", {}, "Subir")));
  return [el("div", { className: "files" }, own.map(m => el("div", { className: "file" },
      el("a", { href: "/api/media/" + m.id, target: "_blank" }, m.mime.startsWith("image/")
        ? el("img", { src: "/api/media/" + m.id, alt: m.title || KINDS[m.kind] })
        : el("span", { className: "pdf" }, "PDF")),
      el("div", {}, m.title || KINDS[m.kind]),
      el("button", { className: "danger", onclick: run(async () => {
        if (!confirm("¿Borrar este archivo?")) return;
        await api(`/trees/${tree.id}/media/${m.id}`, "DELETE");
        await reload();
      }) }, "Borrar")))),
    el("details", {}, el("summary", {}, "Adjuntar imagen o PDF"), form)];
}

function sidePanel() {
  const p = byId(selected);
  if (!p) return el("aside", {}, el("p", { className: "muted" }, "Selecciona una persona del árbol para ver sus datos y documentos."),
    el("p", { className: "muted" }, "Verde: pareja. Doble línea roja: pareja consanguínea. Línea discontinua: adopción. Punto rojo: hijo/a de consanguíneos."));
  const chips = (ids, note) => ids.length
    ? ids.map(([id, extra]) => el("button", { className: "chip", onclick: () => choose(id) }, fullName(byId(id)) + (extra || "")))
    : el("span", { className: "muted" }, note);
  const parents = tree.links.filter(l => l.child_id === p.id).map(l => [l.parent_id, l.kind === "adopted" ? " (adopción)" : ""]);
  const children = tree.links.filter(l => l.parent_id === p.id).map(l => [l.child_id, l.kind === "adopted" ? " (adopción)" : ""]);
  const unions = tree.unions.filter(u => u.partner_a === p.id || u.partner_b === p.id);
  return el("aside", {},
    el("h2", {}, fullName(p)),
    el("div", {}, p.birth_date || p.birth_place ? "Nacimiento: " + [p.birth_text, p.birth_place].filter(Boolean).join(", ") : ""),
    el("div", {}, p.deceased ? "Defunción: " + ([p.death_text, p.death_place].filter(Boolean).join(", ") || "sin datos") : ""),
    p.inbreeding > 0 && el("p", { className: "alert" }, `Progenitores consanguíneos. Coeficiente de consanguinidad: ${(p.inbreeding * 100).toLocaleString("es", { maximumFractionDigits: 2 })} %`),
    p.notes && el("p", { className: "note" }, p.notes),
    el("div", { className: "row" },
      el("button", { onclick: () => personDialog(p) }, "Editar"),
      el("button", { className: "danger", onclick: run(async () => {
        if (!confirm(`¿Borrar a ${fullName(p)}, sus parejas y sus archivos?`)) return;
        await api(`/trees/${tree.id}/persons/${p.id}`, "DELETE");
        await reload();
      }) }, "Borrar")),
    el("h3", {}, "Progenitores"), el("div", {}, chips(parents, "Sin datos")),
    el("h3", {}, "Hijos"), el("div", {}, chips(children, "Ninguno")),
    el("h3", {}, "Parejas y matrimonios"),
    unions.map(u => {
      const other = byId(u.partner_a === p.id ? u.partner_b : u.partner_a);
      return el("div", { className: "union" },
        el("button", { className: "chip", onclick: () => choose(other.id) }, fullName(other)),
        el("div", {}, u.married ? "Matrimonio: " + ([u.marriage_text, u.marriage_place].filter(Boolean).join(", ") || "sin datos") : "Pareja sin matrimonio"),
        u.kinship && el("div", { className: "alert" }, "Consanguíneos: " + u.kinship),
        u.notes && el("p", { className: "note" }, u.notes),
        filesBlock("union_id", u.id, "marriage_cert"),
        el("div", { className: "row" }, el("button", { onclick: () => unionDialog(u) }, "Editar"),
          el("button", { className: "danger", onclick: run(async () => {
            if (!confirm("¿Borrar esta unión y sus documentos?")) return;
            await api(`/trees/${tree.id}/unions/${u.id}`, "DELETE");
            await reload();
          }) }, "Borrar")));
    }),
    el("div", { className: "row" },
      el("button", { onclick: () => unionDialog(null, p.id) }, "+ Vincular pareja existente")),
    el("h3", {}, "Fotografías y documentos"), filesBlock("person_id", p.id, "photo"));
}

// ------------------------------------------------------------ formularios

function personDialog(person = null, parentId = null, relation = null) {
  const p = person || { given_name: "", surname: "", sex: "U", birth_text: "", birth_place: "", deceased: false, death_text: "", death_place: "", notes: "" };
  const rows = el("div");
  const addParent = (id = "", kind = "birth") => {
    const row = el("div", { className: "row parent" },
      el("div", { className: "grow" }, select("parent", [["", "— elegir —"], ...personOptions(person?.id)], id)),
      el("div", {}, select("kind", [["birth", "biológico"], ["adopted", "adoptivo"]], kind)),
      el("button", { type: "button", title: "Quitar", onclick: () => row.remove() }, "✕"));
    rows.append(row);
  };
  tree.links.filter(l => person && l.child_id === person.id).forEach(l => addParent(l.parent_id, l.kind));
  if (parentId) addParent(parentId);
  const deceased = el("input", { type: "checkbox", name: "deceased", checked: p.deceased });
  const dates = { placeholder: "12/05/1890, 1890 o h. 1890" };
  const title = person ? "Editar persona"
    : relation?.type === "parent" ? `Nuevo/a progenitor/a de ${fullName(byId(relation.person_id))}`
    : relation?.type === "partner" ? `Nueva pareja de ${fullName(byId(relation.person_id))}`
    : parentId ? `Nuevo/a hijo/a de ${fullName(byId(parentId))}` : "Nueva persona";
  openDialog(title, [
    field("Nombre", "given_name", p.given_name, { maxLength: 150, autofocus: true }),
    field("Apellidos", "surname", p.surname, { maxLength: 150 }),
    relation?.type === "parent" && el("label", {}, "Tipo de progenitor/a",
      select("relation_kind", [["birth", "Biológico/a"], ["adopted", "Adoptivo/a"]], "birth")),
    el("label", {}, "Sexo", select("sex", [["U", "Sin especificar"], ["F", "Mujer"], ["M", "Hombre"]], p.sex)),
    el("div", { className: "row" }, el("div", { className: "grow" }, field("Fecha de nacimiento", "birth_date", p.birth_text, dates)),
      el("div", { className: "grow" }, field("Lugar de nacimiento", "birth_place", p.birth_place))),
    el("label", {}, deceased, " Ha fallecido"),
    el("div", { className: "row" }, el("div", { className: "grow" }, field("Fecha de defunción", "death_date", p.death_text, dates)),
      el("div", { className: "grow" }, field("Lugar de defunción", "death_place", p.death_place))),
    el("label", {}, "Progenitores"), rows,
    el("button", { type: "button", onclick: () => addParent() }, "+ Progenitor"),
    el("label", {}, "Notas", el("textarea", { name: "notes", rows: 3, value: p.notes })),
  ], async form => {
    const body = Object.fromEntries(new FormData(form));
    delete body.parent; delete body.kind;
    body.deceased = deceased.checked;
    if (relation) {
      body.relation = { ...relation };
      if (relation.type === "parent") body.relation.kind = body.relation_kind;
    }
    delete body.relation_kind;
    body.parents = [...rows.children].map(r => ({ id: Number(r.querySelector("[name=parent]").value), kind: r.querySelector("[name=kind]").value }))
      .filter(x => x.id);
    const r = await api(`/trees/${tree.id}/persons` + (person ? "/" + person.id : ""), person ? "PUT" : "POST", body);
    selected = r.id;
    await reload();
  });
}

function unionDialog(union = null, personId = "") {
  if (tree.persons.length < 2) return toast("Primero añade al menos dos personas.");
  const u = union || { partner_a: personId, partner_b: "", married: true, marriage_text: "", marriage_place: "", notes: "" };
  const options = [["", "— elegir —"], ...personOptions()];
  const married = el("input", { type: "checkbox", name: "married", checked: u.married });
  openDialog(union ? "Editar unión" : "Nueva pareja", [
    el("label", {}, "Primera persona", select("partner_a", options, u.partner_a)),
    el("label", {}, "Segunda persona", select("partner_b", options, u.partner_b)),
    el("label", {}, married, " Hubo matrimonio"),
    field("Fecha de matrimonio", "marriage_date", u.marriage_text, { placeholder: "12/05/1890, 1890 o h. 1890" }),
    field("Lugar de matrimonio", "marriage_place", u.marriage_place),
    el("label", {}, "Notas", el("textarea", { name: "notes", rows: 3, value: u.notes })),
  ], async form => {
    const body = Object.fromEntries(new FormData(form));
    body.partner_a = Number(body.partner_a);
    body.partner_b = Number(body.partner_b);
    body.married = married.checked;
    if (!body.partner_a || !body.partner_b) throw new Error("Elige las dos personas");
    await api(`/trees/${tree.id}/unions` + (union ? "/" + union.id : ""), union ? "PUT" : "POST", body);
    await reload();
  });
}

run(async () => { await api("/me"); await showTrees(); })().catch(() => {});
