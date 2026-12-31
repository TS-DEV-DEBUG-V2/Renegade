// The home page: the newest version, and videos if there are some.
const REPO = "https://api.github.com/repos/TS-DEV-DEBUG-V2/Renegade";

async function version() {
  const answer = await fetch(`${REPO}/releases?per_page=5`);
  if (!answer.ok) return;
  const release = (await answer.json()).find((r) => !r.draft);
  const file = release?.assets.find((a) => a.name.endsWith("windows-x86_64.zip"));
  if (!file) return;
  document.getElementById("download").href = file.browser_download_url;
  const size = Math.round(file.size / 1e6);
  document.getElementById("version").textContent =
    `Version ${release.tag_name.replace(/^v/, "")}, ${size} MB. 64-bit Windows 10 or 11. Free, with nothing to install.`;
}

// data/videos.json is a list such as [{ "id": "the id of a YouTube video", "title": "What it shows" }].
async function videos() {
  const list = await (await fetch("data/videos.json")).json();
  const section = document.getElementById("videos");
  for (const { id, title } of list) {
    const frame = document.createElement("iframe");
    frame.src = `https://www.youtube-nocookie.com/embed/${encodeURIComponent(id)}`;
    Object.assign(frame, { title, loading: "lazy", allowFullscreen: true });
    frame.style.cssText = "width:100%;aspect-ratio:16/9;border:0";
    section.querySelector(".videos").append(frame);
  }
  section.hidden = list.length === 0;
}

// Without these the page still has a link to all releases.
version().catch(() => {});
videos().catch(() => {});
