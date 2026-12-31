// The list of what runs. Tests of the developers are in data/compatibility.json, and everybody else's are the answers to a
// form on GitHub, which are read from there. Closing one as "not planned" takes it off the list.
const ISSUES = "https://api.github.com/repos/TS-DEV-DEBUG-V2/Renegade/issues?labels=compatibility&state=all&per_page=100";
const STATES = { "Playable": "playable", "Reaches its menu": "menu", "Shows something": "shows", "Does not start": "fails" };
const KEPT_FOR = 5 * 60 * 1000;
const FIELDS = {
  "Game or program and its version": "game", "How far it gets": "state", "Version of Renegade": "renegade",
  "Computer": "computer", "Notes": "notes",
};

/** The answers of a form, as GitHub writes them: a heading for each question, and the text below. */
function answers(body) {
  const test = {};
  for (const part of body.replace(/\r/g, "").split(/^### /m).slice(1)) {
    const end = part.indexOf("\n");
    const field = FIELDS[part.slice(0, end).trim()];
    const text = part.slice(end).trim();
    if (field && text !== "_No response_") test[field] = text;
  }
  return test;
}

/** One name for all versions of a game. */
const name = (game) => game.split("\n")[0].replace(/[\s,(]+v?\d+(\.\d+)+\)?.*$/i, "").trim().slice(0, 90) || game.slice(0, 90);

async function reports() {
  const kept = JSON.parse(sessionStorage.getItem("reports") ?? "null");
  if (kept && Date.now() - kept.at < KEPT_FOR) return kept.tests;
  const tests = [];
  for (let page = 1; page <= 10; page++) {
    const answer = await fetch(`${ISSUES}&page=${page}`);
    if (!answer.ok) throw new Error(`GitHub answered ${answer.status}`);
    const issues = await answer.json();
    for (const issue of issues) {
      const test = answers(issue.body ?? "");
      if (issue.pull_request || issue.state_reason === "not_planned" || !test.game || !(test.state in STATES)) continue;
      const isDeveloper = ["OWNER", "MEMBER", "COLLABORATOR"].includes(issue.author_association);
      tests.push({ ...test, by: isDeveloper ? "developer" : "user", date: issue.created_at.slice(0, 10), link: issue.html_url });
    }
    if (issues.length < 100) break;
  }
  sessionStorage.setItem("reports", JSON.stringify({ at: Date.now(), tests }));
  return tests;
}

function element(kind, about = {}, ...inside) {
  const made = Object.assign(document.createElement(kind), about);
  made.append(...inside.filter(Boolean));
  return made;
}

function show(tests) {
  const wanted = document.getElementById("search").value.trim().toLowerCase();
  const state = document.getElementById("state").value;
  const by = document.getElementById("by").value;
  const games = new Map();
  for (const test of tests) {
    if (by && test.by !== by) continue;
    const title = name(test.game);
    const key = title.toLowerCase().normalize("NFD").replace(/[^a-z0-9]/g, "") || title;
    if (!games.has(key)) games.set(key, { title, tests: [] });
    games.get(key).tests.push(test);
  }
  const rows = [...games.values()].map((game) => {
    // The newest test says how it is now.
    game.tests.sort((a, b) => b.date.localeCompare(a.date));
    return game;
  }).filter((g) => g.title.toLowerCase().includes(wanted) && (!state || g.tests[0].state === state))
    .sort((a, b) => a.title.localeCompare(b.title));

  document.getElementById("games").replaceChildren(...rows.map(({ title, tests }) => element("details", { className: "game" },
    element("summary", {},
      element("b", { textContent: title }),
      element("span", { className: `state ${STATES[tests[0].state]}`, textContent: tests[0].state }),
      element("span", { className: "count", textContent: tests.length === 1 ? "1 test" : `${tests.length} tests` })),
    ...tests.map((test) => element("div", { className: "test" },
      element("div", { className: "about" },
        element("span", { className: `tag ${test.by}`, textContent: test.by === "developer" ? "Developer added" : "User added" }),
        element("span", { className: `state ${STATES[test.state]}`, textContent: test.state }),
        element("span", { textContent: `Renegade ${test.renegade ?? "?"}` }),
        test.computer && element("span", { textContent: test.computer }),
        element("span", { textContent: test.date }),
        test.link && element("a", { href: test.link, textContent: "On GitHub" })),
      test.notes && element("p", { textContent: test.notes }))))));
  const count = rows.length === 1 ? "1 game or program" : `${rows.length} games and programs`;
  return rows.length ? count : "Nothing like that was tested yet. You can be the first.";
}

async function start() {
  const status = document.getElementById("status");
  let tests = (await (await fetch("data/compatibility.json")).json()).map((test) => ({ ...test, by: "developer" }));
  let trouble = "";
  const update = () => { status.textContent = show(tests) + trouble; };
  update();
  for (const id of ["search", "state", "by"]) document.getElementById(id).addEventListener("input", update);
  try {
    tests = tests.concat(await reports());
  } catch {
    trouble = ". The tests of users could not be loaded from GitHub. Try again later";
  }
  update();
}

/** The form starts with the newest version filled in. */
async function fill() {
  const answer = await fetch("https://api.github.com/repos/TS-DEV-DEBUG-V2/Renegade/releases/latest");
  if (!answer.ok) return;
  const version = (await answer.json()).tag_name.replace(/^v/, "");
  document.getElementById("add").href += `&renegade=${encodeURIComponent(version)}`;
}

fill().catch(() => {});
start().catch(() => { document.getElementById("status").textContent = "The list could not be loaded. Reload the page to try again."; });
