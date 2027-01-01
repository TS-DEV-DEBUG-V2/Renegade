// What web pages find on a console and nowhere else: `window.nx`, and buttons instead of a keyboard. Runs before the page.
(() => {
    "use strict";
    if (window.nx) return;
    const tell = (what, text = "") => window.ipc.postMessage(JSON.stringify([what, String(text)]));
    const nothing = () => {};
    const assigned = new Map();

    // The bar at the bottom that says what buttons do.
    let bar = null;
    const draw = () => {
        if (!document.body) return;
        if (!bar) {
            const host = document.createElement("div");
            host.style.cssText = "position:fixed;right:28px;bottom:18px;z-index:2147483647;pointer-events:none";
            bar = host.attachShadow({ mode: "closed" });
            document.documentElement.append(host);
        }
        const shown = [...assigned].filter(([, a]) => a.label);
        bar.replaceChildren(...shown.map(([key, a]) => {
            const one = document.createElement("span");
            const button = document.createElement("b");
            one.style.cssText = "font:600 20px 'Segoe UI',sans-serif;color:#fff;background:#141218d9;border-radius:99px;"
                + "padding:5px 16px 6px 6px;margin-left:10px;display:inline-block";
            button.style.cssText = "background:#fff;color:#141218;border-radius:99px;padding:1px 9px;margin-right:8px";
            button.textContent = key;
            one.append(button, a.label);
            return one;
        }));
    };
    const footer = {
        setAssign(key, label, run, options) {
            assigned.set(key, { label: label || "", run: typeof run === "function" ? run : nothing, options });
            draw();
        },
        unsetAssign(key) { assigned.delete(key); draw(); },
        setFixed: nothing,
    };
    window.nx = {
        footer,
        endApplet: () => tell("end"),
        sendMessage: text => { tell("message", text); return true; },
        open: nothing,
        addEventListener: nothing,
        playReport: { setCounterSetIdentifier: nothing, incrementCounter: nothing },
        play: { playSystemSe: nothing },
        canHistoryBack: () => history.length > 1,
    };
    // Buttons can be given out before there is a page.
    addEventListener("DOMContentLoaded", draw);

    const focusable = "a[href],button,input,select,textarea,[tabindex],[onclick]";
    const visible = e => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden" && !e.disabled;
    };
    // The nearest thing in a direction gets the focus. Without one, the page moves.
    const go = (x, y) => {
        const now = document.activeElement && document.activeElement !== document.body ? document.activeElement : null;
        const all = [...document.querySelectorAll(focusable)].filter(e => e !== now && visible(e));
        const middle = e => { const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
        const from = now ? middle(now) : [innerWidth / 2, y < 0 ? innerHeight : 0];
        let best = null, least = Infinity;
        for (const e of all) {
            const at = middle(e), dx = at[0] - from[0], dy = at[1] - from[1];
            const along = dx * x + dy * y, aside = Math.abs(dx * y) + Math.abs(dy * x);
            if (along > 1 && along + aside * 2 < least) [best, least] = [e, along + aside * 2];
        }
        if (best && least < innerHeight * 1.5) {
            best.focus({ preventScroll: true });
            best.scrollIntoView({ block: "nearest", behavior: "smooth" });
        } else {
            (document.scrollingElement || document.documentElement).scrollBy({ left: x * 120, top: y * 120, behavior: "smooth" });
        }
    };
    const codes = { Left: [37, "ArrowLeft", -1, 0], Up: [38, "ArrowUp", 0, -1], Right: [39, "ArrowRight", 1, 0], Down: [40, "ArrowDown", 0, 1], A: [13, "Enter"] };
    const press = (code, key, down) => {
        const event = new KeyboardEvent(down ? "keydown" : "keyup", { key, code: key, bubbles: true, cancelable: true });
        for (const name of ["keyCode", "which"]) Object.defineProperty(event, name, { get: () => code });
        return (document.activeElement || document.body || document).dispatchEvent(event);
    };
    const back = () => {
        const a = assigned.get("B");
        if (a) a.run();
        else if (history.length > 1 && navigation?.canGoBack) history.back();
        else tell("close");
    };
    // Called for the buttons of a gamepad.
    Object.defineProperty(window, "renegade", { value: button => {
        if (button === "B") return back();
        const code = codes[button];
        if (code && button !== "A") {
            if (press(code[0], code[1], true)) go(code[2], code[3]);
            return press(code[0], code[1], false);
        }
        const a = assigned.get(button);
        if (a && button !== "A") return a.run();
        if (button === "A") {
            const passes = press(code[0], code[1], true);
            press(code[0], code[1], false);
            const now = document.activeElement;
            if (now && now !== document.body) { if (passes) now.click(); }
            else if (a) a.run();
        }
    } });
    // Some pages turn touches off, as they are made for buttons. A tap on something that can be chosen still chooses it.
    let tap = null;
    addEventListener("touchstart", event => {
        const t = event.touches[0];
        tap = event.touches.length === 1 ? { x: t.clientX, y: t.clientY, on: event.target.closest?.(focusable) } : null;
    }, { capture: true, passive: true });
    addEventListener("click", () => { tap = null; }, true);
    addEventListener("touchend", event => {
        const now = tap, t = event.changedTouches[0], address = location.href;
        if (!now?.on || Math.hypot(t.clientX - now.x, t.clientY - now.y) > 12) return;
        setTimeout(() => {
            if (tap !== now || !event.defaultPrevented || location.href !== address) return;
            tap = null;
            now.on.focus({ preventScroll: true });
            now.on.click();
        }, 60);
    }, { capture: true, passive: true });
    // What Renegade shows in the corners of its window.
    let corners = null;
    Object.defineProperty(window, "renegadeTells", { value: (left, right) => {
        if (!corners) {
            const host = document.createElement("div");
            host.style.cssText = "position:fixed;inset:0;z-index:2147483647;pointer-events:none";
            const shadow = host.attachShadow({ mode: "closed" });
            corners = ["left", "right"].map(side => {
                const box = document.createElement("div");
                box.style.cssText = `position:absolute;top:14px;${side}:14px;padding:7px 12px;border-radius:9px;`
                    + "background:#16141cd9;color:#cfcad8;font:600 15px 'Segoe UI',sans-serif;white-space:pre";
                shadow.append(box);
                return box;
            });
            document.documentElement.append(host);
        }
        [left, right].forEach((text, i) => {
            corners[i].textContent = text;
            corners[i].style.display = text ? "" : "none";
        });
    } });
    // A field for text needs the keyboard. Everything else gives it back, as gamepads follow it.
    const writes = e => e && (e.isContentEditable || e.tagName === "TEXTAREA"
        || e.tagName === "INPUT" && !/^(button|submit|checkbox|radio|range|color|image|reset)$/.test(e.type));
    const leave = () => setTimeout(() => { if (!writes(document.activeElement)) tell("unfocused"); }, 30);
    for (const name of ["pointerup", "touchend", "click", "focusout"]) addEventListener(name, leave, { capture: true, passive: true });
    addEventListener("keydown", event => {
        if (!event.isTrusted) return;
        if (event.key === "Escape") { event.preventDefault(); back(); return; }
        if (event.key === "F11") { event.preventDefault(); tell("fullscreen"); return; }
        // Keys do what they do in the game, except where something is typed.
        const at = event.target;
        const types = at && (at.isContentEditable || /^(TEXTAREA|SELECT)$/.test(at.tagName)
            || at.tagName === "INPUT" && !/^(button|submit|checkbox|radio)$/.test(at.type));
        if (!types && !event.ctrlKey && !event.altKey && !event.metaKey && event.code !== "Tab") {
            event.preventDefault();
            event.stopImmediatePropagation();
            tell("key", event.code);
        }
    }, true);
})();
