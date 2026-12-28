"use strict";
const $ = (id) => document.getElementById(id);
const demo = {
  name: "Mira Sol",
  story:
    "A retired orbital pilot runs the last bookshop on Mars. One morning, a map falls from a book she has never seen before.",
  image: "",
  hair: 0,
  suit: 0,
  mood: 0,
};
const choices = ["name", "story", "hair", "suit", "mood"];
let imageId = "",
  portraitData = "";
let generating = "";
const labels = { portrait: "Portrait", expressions: "Expressions", costume: "Wardrobe", poses: "Poses" };
const palettes = [
  ["#ed723c", "#a94328"],
  ["#1c9e94", "#176061"],
  ["#8974de", "#554791"],
  ["#dc4751", "#972e41"],
];
const ink = "#1b3440",
  paper = "#fffbef";
let snapshot = null,
  busy = false;
const brief = () => ({
  name: $("name").value.trim(),
  story: $("story").value.trim(),
  image: imageId,
  hair: $("hair").selectedIndex,
  suit: $("suit").selectedIndex,
  mood: $("mood").selectedIndex,
});
function dirty() {
  const base = snapshot?.brief || demo;
  const current = brief();
  return imageId !== (base.image || "") || choices.some((k) => current[k] !== base[k]);
}
let saveTimer,
  saving = null;
function valid() {
  const b = brief();
  return Boolean(b.name && b.story);
}
function setInputs(b) {
  imageId = b.image || "";
  portraitData = imageId ? snapshot.portraitData : "";
  for (const key of choices)
    if (typeof b[key] === "string") $(key).value = b[key];
    else $(key).selectedIndex = b[key];
}
const group = (x, y, s, body, rotate = 0) =>
  `<g transform="translate(${x} ${y}) rotate(${rotate}) scale(${s})">${body}</g>`;
const star = (x, y, size) =>
  group(
    x,
    y,
    size,
    '<path fill="#f3c661" stroke="none" d="M0 -12 Q1 0 10 0 Q1 1 0 12 Q-1 1 -10 0 Q-1 -1 0 -12Z"/>',
  );
const txt = (x, y, value, size = 12, fill = ink) =>
  `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" font-family="monospace" letter-spacing="1.25" stroke="none" font-weight="bold">${value}</text>`;

// Shapes use only fixed geometry and palette indices. User text is assigned through the DOM.
function head(hair, expression = 0) {
  const color = ["#e5e3dd", "#253549", "#ad5130"][hair];
  const back = [
    '<circle cx="19" cy="-49" r="24"/><path fill="none" d="M9 -63Q31 -54 28 -40M4 -57Q17 -54 19 -40"/><path d="M-43 6Q-53 -52 0 -50Q54 -50 41 11Z"/>',
    '<path d="M-51 34Q-48 -52 -8 -54Q49 -64 47 6L54 35Q19 43 -51 34Z"/>',
    '<path d="M-46 14Q-64 0 -51 -16Q-60 -38 -39 -42Q-35 -64 -13 -55Q4 -74 19 -55Q40 -65 44 -38Q64 -36 52 -10Q62 9 43 21Z"/>',
  ][hair];
  const fringe = [
    "M-42 2Q-50 -50 -2 -48Q45 -54 42 3Q10 -3 1 -29Q-4 -12 -42 2Z",
    "M-43 0Q-37 -54 -3 -50Q44 -53 43 0L34 -13L14 -14L9 -23L7 -14L-28 -14Z",
    "M-43 2Q-54 -21 -34 -29Q-22 -52 -3 -37Q14 -52 28 -32Q51 -33 43 1Q30 0 26 -15Q17 -5 5 -18Q-6 -6 -16 -15Q-20 -4 -32 -11Z",
  ][hair];
  const brows = [
    "M-29 -6Q-21 -12 -13 -7M12 -9Q22 -17 28 -10",
    "M-29 -10L-12 -5M12 -5L29 -10",
    "M-28 -8Q-21 -15 -12 -9M12 -9Q21 -15 28 -8",
    "M-28 -11Q-20 -17 -12 -12M12 -11Q20 -17 28 -12",
  ][expression];
  const mouth = [
    "M-9 26Q0 33 10 23",
    "M-8 27Q0 24 8 27",
    "M-12 23Q0 45 13 22Z",
    "M-5 29Q-6 21 0 21Q7 21 5 29Z",
  ][expression];
  return `<g fill="${color}">${back}</g>
 <g fill="#bf7354"><circle cx="-39" cy="12" r="9"/><circle cx="39" cy="12" r="9"/></g>
 <path fill="#e6a77a" d="M-39 -7Q-35 -39 0 -39Q38 -40 39 -6L36 16Q33 40 2 46Q-33 43 -37 13Z"/>
 <path fill="${color}" d="${fringe}"/>
 <path fill="none" d="${brows}"/>
 <path fill="#c87954" stroke-width="1.6" d="M1 7L-4 17L3 18"/>
 <path fill="${expression > 1 ? ink : "none"}" d="${mouth}"/>
 <g fill="none" stroke-width="3"><circle cx="-20" cy="6" r="14"/><circle cx="20" cy="6" r="14"/><path d="M-6 4Q0 0 6 4M34 4L41 0M-34 4L-41 0"/></g>
 ${expression === 2 ? '<path fill="none" d="M-26 8Q-21 -1 -15 8M15 8Q21 -1 26 8"/>' : '<g stroke="none" fill="#172e39"><ellipse cx="-19" cy="6" rx="3" ry="5"/><ellipse cx="21" cy="6" rx="3" ry="5"/></g>'}
 <path stroke="#ae6248" stroke-width="1.5" d="M-31 21l5 3m51 0l6 -3"/>
 <g fill="#f7cc64"><circle cx="-41" cy="21" r="4"/><circle cx="41" cy="21" r="4"/></g>`;
}
function uniform(suit, pose = 0) {
  const [main, shade] = palettes[suit];
  const legs =
    pose === 1 ? "M-14 80L-29 112L-48 139M14 80L36 106L44 140" : "M-14 80L-18 141M14 80L20 141";
  const arms = [
    "M-31 23L-46 55L-42 74M31 23L46 55L42 74",
    "M-31 23L-49 38L-63 21M31 23L51 49L36 67",
    "M-31 23L-50 46L-31 63M31 23L56 9L63 -19",
  ][pose];
  return `<path d="${legs}" stroke-width="30"/><path d="${legs}" stroke-width="20" stroke="#476277"/>
 <path stroke-width="19" d="${pose === 1 ? "M-48 142h-9M44 142h9" : "M-18 143h-9M20 143h9"}"/>
 <path d="${arms}" stroke-width="28" fill="none"/><path d="${arms}" stroke-width="20" stroke="${main}" fill="none"/>
 <path fill="${main}" d="M-24 6Q-40 10 -35 38L-29 82H29L35 38Q40 10 24 6Z"/>
 <path fill="${shade}" stroke="none" d="M-27 75H27L31 24Q25 67 -28 64Z"/>
 <path fill="${paper}" d="M-30 6Q0 -9 30 6L25 21Q0 30 -25 21Z"/>
 <path fill="none" d="M0 25V77"/><path fill="#f5c353" d="M-27 36H-7V52H-27Z"/>
 <circle cx="17" cy="41" r="9" fill="${paper}"/><path d="M12 44L17 36L22 44" fill="#5f92a7"/>
 <rect x="-31" y="72" width="62" height="12" rx="4" fill="${ink}"/>
 <rect x="-10" y="70" width="20" height="16" rx="3" fill="#f5c353"/>`;
}
function drawing(b, k) {
  if (k === "portrait")
    return `<circle cx="180" cy="135" r="101" fill="#f5cd73" stroke="none"/>
 <path fill="#f4ebd7" d="M66 280Q70 216 146 198L211 198Q290 214 295 280Z"/><path fill="#426976" d="M112 208L139 199L181 237L220 199L247 208L201 280H161Z"/>
 ${group(180, 136, 1.64, head(b.hair))}${star(48, 107, 1.2)}${star(296, 57, 0.9)}${star(313, 163, 1.4)}`;
  if (k === "expressions")
    return [
      [0, 3, 1],
      [1, 0, 3],
      [2, 3, 0],
    ][b.mood]
      .map(
        (e, i) =>
          group(96 + 174 * i, 129, 1.23, head(b.hair, e)) +
          txt(55 + 174 * i, 220, ["AT REST", "FOCUSED", "DELIGHT", "SURPRISE"][e]),
      )
      .join("");
  if (k === "costume")
    return (
      group(104, 66, 1.15, uniform(b.suit)) +
      palettes[b.suit]
        .concat([ink, "#f5c353"])
        .map(
          (c, i) =>
            `<rect x="218" y="${53 + i * 42}" width="31" height="31" rx="7" stroke="none" fill="${c}"/>` +
            txt(262, 74 + i * 42, c.toUpperCase()),
        )
        .join("")
    );
  return [0, 1, 2]
    .map((i) =>
      group(
        98 + i * 173,
        100,
        0.9,
        uniform(b.suit, i) + group(0, -27, 0.76, head(b.hair), [0, -9, 8][i]),
      ),
    )
    .join("");
}
function photoArt() {
  return dirty() ? {} : snapshot?.artwork || {};
}
function showPhoto(id, data) {
  const node = $(id);
  node.hidden = !data;
  if (data) node.src = "data:image/jpeg;base64," + data;
  else node.removeAttribute("src");
}
function sheet() {
  if (!imageId) return $("art").firstElementChild;
  const art = photoArt();
  const panels = [portraitData, art.design, art.scene].filter(Boolean);
  const root = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  root.setAttribute("viewBox", "0 0 1600 " + panels.length * 980);
  panels.forEach((data, i) => {
    const title = document.createElementNS(root.namespaceURI, "text");
    title.setAttribute("x", 30);
    title.setAttribute("y", i * 980 + 44);
    title.setAttribute("font-size", 30);
    title.textContent = brief().name + "  /  " + ["Identity", "Character design", "Storyboard"][i];
    const img = document.createElementNS(root.namespaceURI, "image");
    img.setAttribute("width", 1600);
    img.setAttribute("height", 900);
    img.setAttribute("y", i * 980 + 60);
    img.setAttribute("href", "data:image/jpeg;base64," + data);
    root.append(title, img);
  });
  return root;
}
function paint() {
  $("art").hidden = !!imageId;
  $("production").hidden = !imageId;
  showPhoto("reference", portraitData);
  if (imageId) {
    const art = photoArt();
    const plan = !dirty() && snapshot?.production;
    const allowed = plan?.design || !plan || !snapshot.plan.approved;
    $("checks").hidden = !plan;
    if (plan) {
      const revision = snapshot.board.revision;
      $("checkTitle").textContent = "Axiom checks · revision " + revision;
      const rows = [
        ["Identity", snapshot.plan.approved ? "Confirmed" : "Ready to confirm", imageId],
        [
          "Design",
          art.design ? "Available" : allowed ? "Ready to generate" : "Unavailable",
          snapshot.review.design,
        ],
        [
          "Storyboard",
          art.scene ? "Available" : plan.scene ? "Ready to generate" : "Waiting for design",
          snapshot.review.scene,
        ],
        [
          "Local export",
          plan.exportable
            ? "Exported"
            : plan.publish || plan.build
              ? "Ready to export"
              : "Waiting for artwork",
        ],
      ];
      $("decisions").replaceChildren(
        ...rows.map(([name, status, hash]) => {
          const card = document.createElement("div"),
            heading = document.createElement("b"),
            value = document.createElement("span");
          heading.textContent = name;
          value.textContent = status;
          card.append(heading, value);
          if (hash) {
            const code = document.createElement("code");
            code.textContent = hash.slice(0, 12);
            code.title = hash;
            card.append(code);
          }
          return card;
        }),
      );
    }
    for (const stage of ["design", "scene"]) {
      showPhoto(stage + "Image", art[stage]);
      $(stage).disabled = busy || !valid() || !(stage === "design" ? allowed : plan?.scene);
      $(stage).textContent =
        generating === stage
          ? "Generating…"
          : art[stage]
            ? "Regenerate"
            : stage === "design"
              ? "Generate design"
              : "Generate storyboard";
      $(stage).hidden = !!(!dirty() && snapshot && !snapshot.plan.build && art[stage]);
    }
    $("designNote").textContent = art.design
      ? "Check the face, clothing and expressions against the portrait."
      : allowed
        ? "Generating the design confirms this portrait and creates full-body views and expressions."
        : "Edit the brief to start a new revision.";
    $("sceneNote").textContent = art.scene
      ? "Check that the same character appears across all three shots."
      : art.design
        ? "Use this design and portrait to illustrate the story."
        : "Generate the design first. It guides the wardrobe across scenes.";
    return;
  }
  const b = brief(),
    preview = !snapshot || dirty();
  drawSample($("art"), b, snapshot, preview);
}
function drawSample(container, b, saved, preview) {
  const fragments = Object.keys(labels).map((k, i) => {
    const stamp = saved?.board[k],
      current = !preview && stamp && saved.plan[k],
      recipe = current ? saved.recipes[stamp] : b;
    const status = current ? "V" + stamp : "PREVIEW";
    const w = i % 2 ? 544 : 360,
      h = i < 2 ? 280 : 260;
    return group(
      i % 2 ? 392 : 16,
      i < 2 ? 66 : 362,
      1,
      `<svg width="${w}" height="${h}" overflow="hidden">
  <rect width="${w}" height="${h}" fill="${["#254c56", "#fffaf0", "#f9e4c3", "#d6e8df"][i]}" stroke="none"/>
  ${drawing(recipe, k)}
  ${txt(16, 24, "0" + (i + 1) + "  " + labels[k].toUpperCase(), 12, i ? ink : paper)}
  ${txt(w - 110, 24, status, 11, i ? ink : paper)}</svg>`,
    );
  });
  container.innerHTML = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 952 640" role="img" aria-label="Character reference sheet" stroke="${ink}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" fill="none"><desc></desc>
 <rect width="952" height="640" fill="#edece2" stroke="none"/>
 ${txt(19, 39, "", 21)}${txt(645, 36, "AXIOM  /  CHARACTER REFERENCE", 14)}
 ${fragments.join("")}</svg>`;
  container.querySelector("text").textContent = b.name.slice(0, 38);
  container.querySelector("desc").textContent = b.story;
}
function shots() {
  const tasks = [
    [
      "Wide · establish",
      "Introduce the setting in a wide frame. Show the full silhouette and a clear starting action.",
    ],
    [
      "Close · reaction",
      "Cut to a close reaction at the turning point. Keep the lighting direction consistent.",
    ],
    [
      "Medium · resolve",
      "Return to a medium portrait as the character makes a decision. Leave space for the next scene.",
    ],
  ];
  return tasks.map(([title, instruction], i) => ({
    title,
    reference: snapshot.references[i].asset,
    revision: snapshot.references[i].revision,
    prompt:
      snapshot.brief.name +
      " — " +
      snapshot.brief.story +
      " " +
      instruction +
      " Use the attached reference sheet for identity and wardrobe.",
  }));
}
function render() {
  const p = snapshot?.plan,
    b = snapshot?.board,
    edited = dirty();

  const ready = !edited && (imageId ? snapshot?.production?.exportable : p?.exportable);
  $("history").disabled = busy || !snapshot || !!saving;
  $("paid").disabled = busy || !provider()?.configured || !provider()?.remaining;
  for (const id of ["provider", "extend", "refreshProviders"]) $(id).disabled = busy;
  $("portrait").disabled = busy;
  $("portrait").textContent = generating === "portrait" ? "Generating…" : "Generate portrait from brief";
  $("upload").disabled = busy;
  $("upload").textContent = imageId ? "Replace character image" : "Upload character image";
  $("remove").hidden = !imageId;
  $("remove").disabled = busy;
  $("sample").hidden = !!imageId;
  $("help").textContent = imageId
    ? "This is the identity reference. Editing the story keeps it until you replace or regenerate it."
    : "PNG, JPEG or WebP · up to 12 MB. Saved locally with your board.";
  $("paletteTitle").textContent = imageId ? "Accent palette" : "Suit palette";
  $("moodTitle").textContent = imageId ? "Emotional emphasis" : "Expression set";
  const options = ["Curiosity", "Determination", "Delight"];
  options.forEach((value, i) => ($("mood").options[i].textContent = value));
  $("title").textContent = brief().name || "Character board";
  $("state").textContent = saving
    ? "Saving…"
    : edited
      ? "Unsaved changes"
      : !snapshot
        ? "Preview"
        : (ready ? "Exported" : "Saved") + " · r" + b.revision;
  const plan = !edited && snapshot?.production;
  const action = !imageId
    ? ""
    : !plan || !p.approved || (plan.design && !plan.scene)
      ? "design"
      : plan.scene && !plan.build
        ? "scene"
        : "";
  $("next").hidden = !action;
  $("next").dataset.action = action;
  $("next").textContent = action === "scene" ? "Generate storyboard" : "Generate design";
  $("next").disabled = busy || !valid();
  const canExport = !imageId || plan?.build || plan?.publish || ready;
  $("svg").textContent = imageId ? "Export SVG" : "Export sample SVG";
  $("svg").disabled = busy || !valid() || !canExport;
  $("svg").classList.toggle("primary", !action);
  $("guide").textContent = generating
    ? "Generating with " + provider().title + ". Keep this page open."
    : !valid()
      ? "Enter a name and story to save this brief."
      : !imageId
        ? "This drawing is an offline sample. Generate a portrait or upload an image to illustrate your story."
        : ready
          ? "Exported locally. Edit the brief to create another version."
          : canExport
            ? "Check the artwork before exporting. Export locks this version and unlocks the prompt pack."
            : action === "scene"
              ? "Check the design before generating the storyboard."
              : "Generate the design to use this portrait as your identity reference.";
  $("shots").hidden = !ready;
  $("packet").disabled = busy;
  $("undo").hidden = !edited;
  $("undo").disabled = busy || !!saving;
  $("saved").disabled = busy;
  $("new").disabled = busy;
  for (const id of choices) $(id).disabled = busy;
  $("refs").hidden = !!imageId;
  $("refs").replaceChildren();
  for (const [key, label] of Object.entries(labels)) {
    const card = document.createElement("div"),
      sub = document.createElement("small");
    const stamp = b?.[key];
    card.textContent = label;
    card.classList.toggle("stale", !!stamp && !p?.[key]);
    sub.textContent = !stamp ? "Not built" : (p[key] ? "Current" : "Stale") + " · v" + stamp;
    card.append(sub);
    $("refs").append(card);
  }
  if (ready) {
    const list = $("shots").querySelector("ol");
    list.replaceChildren();
    for (const shot of shots()) {
      const li = document.createElement("li"),
        heading = document.createElement("b"),
        body = document.createElement("p");
      heading.textContent = shot.title + " · " + shot.reference + " v" + shot.revision;
      body.textContent = shot.prompt;
      li.append(heading, body);
      list.append(li);
    }
  }
  paint();
}
const api = (command, args = {}) => studioRequest({ op: "board", command, ...args });
function remember(board) {
  snapshot = board;
  sessionStorage.setItem("character.board", board.id);
  const list = $("saved");
  const existing = Array.from(list.options).find((o) => o.value === board.id);
  existing?.remove();
  list.add(new Option(board.brief.name + " · r" + board.board.revision, board.id), 1);
  list.value = board.id;
}

async function transition(command) {
  const upload = imageId && imageId !== snapshot?.brief.image && ["create", "edit"].includes(command);
  const result = await api(command, {
    id: snapshot?.id,
    revision: snapshot?.board.revision,
    brief: brief(),
    review: snapshot?.review,
    ...(upload ? { portraitData } : {}),
  });
  // An autosave reply must never replace text typed while it was in flight.
  remember(result);
}

async function save(force = false) {
  clearTimeout(saveTimer);
  while (saving) await saving;
  if (!dirty() && (snapshot || !force)) return;
  if (!valid()) throw Error("Enter a name and story, or discard unsaved edits.");
  saving = transition(snapshot ? "edit" : "create");
  render();
  try {
    await saving;
  } finally {
    saving = null;
    render();
  }
}

function changed() {
  clearTimeout(saveTimer);
  $("error").textContent = "";
  render();
  if (valid() && (dirty() || saving)) {
    saveTimer = setTimeout(
      () =>
        save().catch((e) => {
          $("error").textContent = "Could not save. " + e.message;
        }),
      700,
    );
  }
}

async function run(task) {
  if (busy) return;
  busy = true;
  $("error").textContent = "";
  render();
  try {
    await task();
  } catch (error) {
    $("error").textContent = error.message;
  } finally {
    busy = false;
    generating = "";
    $("saved").value = snapshot?.id || "";
    render();
  }
}

async function openBoard(id) {
  const board = await api("read", { id });
  remember(board);
  setInputs(board.brief);
}
async function load() {
  try {
    updateProviders(await api("providers"));
  } catch (error) {
    $("quota").textContent = error.message;
  }
  const projects = await api("list");
  for (const s of projects) $("saved").add(new Option(s.name + " · r" + s.revision, s.id));
  const id = sessionStorage.getItem("character.board");
  if (id) await openBoard(id);
}

async function exportSheet(packet = false) {
  await save(true);
  if (!snapshot.plan.approved) await transition("approve");
  if (snapshot.plan.build) await transition("build");
  if (snapshot.plan.publish) await transition("publish");
  else {
    // Recheck the current revision on repeated downloads, including in other tabs.
    const latest = await api("read", { id: snapshot.id });
    if (latest.board.revision !== snapshot.board.revision)
      throw Error("This board changed. Reopen it before exporting.");
    remember(latest);
  }
  if (!snapshot.plan.exportable || (imageId && !snapshot.production?.exportable))
    throw Error("This version is not ready for export.");
  render();
  if (packet) downloadPacket();
  else download(new XMLSerializer().serializeToString(sheet()), "image/svg+xml", ".svg");
}
function download(text, type, ext) {
  if (!snapshot?.plan.exportable || dirty()) return;
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([text], { type }));
  link.download = "board-" + snapshot.id + "-r" + snapshot.board.revision + ext;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}
$("svg").onclick = () => run(exportSheet);
$("packet").onclick = () => run(() => exportSheet(true));
function downloadPacket() {
  download(
    JSON.stringify(
      {
        id: snapshot.id,
        revision: snapshot.board.revision,
        brief: snapshot.brief,
        assets: snapshot.board,
        artwork: snapshot.review,
        shots: shots(),
      },
      null,
      2,
    ),
    "application/json",
    ".json",
  );
}
$("upload").onclick = () => $("file").click();
$("remove").onclick = () =>
  run(async () => {
    await save();
    imageId = portraitData = "";
    await save();
  });
$("file").onchange = async () => {
  const file = $("file").files[0];
  $("file").value = "";
  if (!file || busy) return;
  return run(async () => {
    await save();
    let bitmap;
    try {
      if (!["image/jpeg", "image/png", "image/webp"].includes(file.type) || file.size > 12000000)
        throw new Error("Choose a PNG, JPEG or WebP up to 12 MB.");
      bitmap = await createImageBitmap(file);
      const scale = Math.min(1, 1280 / Math.max(bitmap.width, bitmap.height));
      const canvas = document.createElement("canvas");
      canvas.width = Math.max(1, Math.round(bitmap.width * scale));
      canvas.height = Math.max(1, Math.round(bitmap.height * scale));
      const context = canvas.getContext("2d");
      context.fillStyle = paper;
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      let data;
      for (const quality of [0.9, 0.75, 0.55, 0.4]) {
        data = canvas.toDataURL("image/jpeg", quality).split(",")[1];
        if (data && data.length <= 1048576) break;
      }
      if (!data || data.length > 1048576) throw new Error("Try a smaller image.");
      const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
      const digest = await crypto.subtle.digest("SHA-256", bytes);
      imageId = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
      portraitData = data;
      await save();
    } finally {
      bitmap?.close();
    }
  });
};
function generate(stage) {
  const selected = provider();
  if (!selected?.configured || !selected.remaining) {
    $("error").textContent = $("quota").textContent;
    $("provider").focus();
    return;
  }
  if (!$("paid").checked) {
    $("error").textContent = "Check Enable paid generation above, then click Generate again.";
    $("paid").focus();
    return;
  }
  return run(async () => {
    if (!valid()) throw Error("Enter a name and story first.");
    await save();
    if (stage === "design" && !snapshot.plan.approved) await transition("approve");
    if (stage !== "portrait" && !snapshot.production?.[stage])
      throw Error("Check the current references before generating.");
    generating = stage;
    render();
    let result;
    try {
      result = await api(stage, {
        provider: selected.id,
        consent: true,
        id: snapshot?.id,
        revision: snapshot?.board.revision,
        review: snapshot?.review,
        brief: brief(),
      });
    } finally {
      try {
        updateProviders(await api("providers"));
      } catch (error) {
        $("quota").textContent = error.message;
      }
    }
    if (stage === "portrait") {
      imageId = result.image;
      portraitData = result.portraitData;
      await save();
    } else remember(result);
  });
}
for (const stage of ["portrait", "design", "scene"]) $(stage).onclick = () => generate(stage);
$("next").onclick = () => generate($("next").dataset.action);
$("saved").onchange = () => {
  const id = $("saved").value;
  if (id)
    run(async () => {
      await save();
      await openBoard(id);
    });
};
$("new").onclick = () =>
  run(async () => {
    await save();
    snapshot = null;
    sessionStorage.removeItem("character.board");
    setInputs(demo);
  });
$("undo").onclick = () => {
  clearTimeout(saveTimer);
  setInputs(snapshot?.brief || demo);
  $("error").textContent = "";
  render();
};
let providers = [];
const provider = () => providers.find((item) => item.id === $("provider").value);
function updateProviders(list) {
  providers = list;
  const choice = $("provider").value || sessionStorage.getItem("character.provider");
  $("provider").replaceChildren(
    ...providers.map(
      (item) =>
        new Option(item.title + " · " + item.model + (item.configured ? "" : " (key needed)"), item.id),
    ),
  );
  $("provider").value =
    providers.find((item) => item.id === choice)?.id ||
    providers.find((item) => item.configured)?.id ||
    providers[0].id;
  showProvider();
}
function showProvider() {
  const item = provider();
  if (!item) return;
  sessionStorage.setItem("character.provider", item.id);
  $("destination").textContent = item.title;
  $("paid").checked = item.configured && sessionStorage.getItem("character.paid") === item.id;
  $("quota").textContent = !item.configured
    ? "Add " + item.variable + " to .env and click Refresh."
    : !item.limit
      ? "Disabled by AXIOM_" + item.id.toUpperCase() + "_DAILY_LIMIT."
      : item.remaining + " of " + item.limit + " local attempts left · resets at 00:00 UTC";
  $("extend").hidden = !item.configured || !item.limit || !!item.remaining;
}
$("provider").onchange = () => {
  sessionStorage.removeItem("character.paid");
  $("error").textContent = "";
  showProvider();
  render();
};
$("paid").onchange = () => {
  sessionStorage.setItem("character.paid", $("paid").checked ? provider().id : "");
  $("error").textContent = "";
};
$("refreshProviders").onclick = () => run(async () => updateProviders(await api("providers")));
$("extend").onclick = () =>
  run(async () => {
    const { id, day, limit } = provider();
    updateProviders(await api("extend", { provider: id, day, limit }));
  });

let versions = [],
  past = null,
  requestNumber = 0;
async function showRevision() {
  const current = ++requestNumber;
  const index = $("versions").selectedIndex;
  const item = versions[index];
  $("older").disabled = index + 1 >= versions.length;
  $("newer").disabled = index <= 0;
  $("pastInfo").hidden = true;
  $("pastStatus").textContent = "Loading revision…";
  try {
    const record = await api("revision", { id: snapshot.id, revision: item.revision, take: item.take });
    if (current !== requestNumber) return;
    past = record;
    $("pastName").textContent = record.brief.name;
    $("pastStory").textContent = record.brief.story;
    const styles = record.portraitData ? ["suit", "mood"] : ["hair", "suit", "mood"];
    $("pastStyles").textContent = styles
      .map((key) => $(key).options[record.brief[key]].textContent)
      .join(" · ");
    showPhoto("pastPortrait", record.portraitData);
    showPhoto("pastDesign", record.artwork.design);
    showPhoto("pastScene", record.artwork.scene);
    $("pastSample").replaceChildren();
    if (!record.portraitData) drawSample($("pastSample"), record.brief, null, true);
    $("copyBrief").disabled = !!dirty();
    $("copyNote").textContent = dirty()
      ? "Wait for autosave or discard unsaved edits before copying a brief."
      : "Copies the brief and portrait. Artwork and approvals stay with the original board.";
    $("pastInfo").hidden = false;
    $("pastStatus").textContent = "";
    $("archive").scrollTop = 0;
  } catch (error) {
    if (current === requestNumber) $("pastStatus").textContent = error.message;
  }
}
$("versions").onchange = showRevision;
for (const [id, step] of [
  ["older", 1],
  ["newer", -1],
])
  $(id).onclick = () => {
    $("versions").selectedIndex += step;
    showRevision();
  };
$("history").onclick = async () => {
  if (!snapshot || busy) return;
  $("pastInfo").hidden = true;
  $("pastStatus").textContent = "Loading history…";
  $("versions").replaceChildren();
  $("older").disabled = $("newer").disabled = true;
  $("archive").showModal();
  const current = ++requestNumber;
  try {
    const entries = await api("history", { id: snapshot.id });
    if (current !== requestNumber) return;
    versions = entries;
    $("versions").replaceChildren(
      ...entries.map(
        (item) =>
          new Option(
            "r" +
              item.revision +
              " · " +
              (item.label === "Published" ? "Exported" : item.label) +
              (item.take ? " #" + item.take : ""),
          ),
      ),
    );
    await showRevision();
  } catch (error) {
    if (current === requestNumber) $("pastStatus").textContent = error.message;
  }
};
$("closeHistory").onclick = () => $("archive").close();
$("archive").onclose = () => {
  requestNumber++;
  past = null;
};
$("copyBrief").onclick = async () => {
  if (!past || dirty() || busy) return;
  const brief = past.brief;
  $("archive").close();
  await run(async () => {
    const copy = await api("create", { brief });
    remember(copy);
    setInputs(copy.brief);
  });
};
for (const key of choices) $(key).oninput = changed;
window.addEventListener("beforeunload", (event) => {
  if (saving || dirty()) {
    event.preventDefault();
    event.returnValue = true;
  }
});
setInputs(demo);
run(load);
