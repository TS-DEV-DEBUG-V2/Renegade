# The website of Renegade

This branch is <https://ts-dev-debug-v2.github.io/Renegade/>. The program itself is on the `main` branch.
GitHub Pages serves `gh-pages`, so push both: `git push origin website website:gh-pages`.

- `pages/` has what is on each page. After a change, `python build.py` puts them into their frame
- `data/compatibility.json` has the tests of the developers. Those of everybody else are read from the
  [compatibility reports](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues?q=label%3Acompatibility) when somebody opens the page.
  To take one off the list, close it as *not planned*
- `data/videos.json` has videos for the start page, such as `[{ "id": "the id on YouTube", "title": "What it shows" }]`

To look at it, run `python -m http.server` here, and open <http://localhost:8000>.
