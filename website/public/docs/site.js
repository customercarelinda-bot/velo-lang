(() => {
    const byId = id => document.getElementById(id);
    const nav = byId("nav"), menu = byId("menu");
    menu.onclick = () => menu.setAttribute("aria-expanded", String(nav.classList.toggle("expanded")));
    byId("theme").onclick = () => {
        const root = document.documentElement;
        root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
        try { localStorage.setItem("velo.docs.theme", root.dataset.theme); } catch {}
    };
    const current = nav.querySelector("[aria-current]");
    if (current && current.getBoundingClientRect().bottom > innerHeight - 18)
        nav.scrollTop = current.offsetTop - nav.clientHeight * 0.45;

    document.querySelectorAll(".copy").forEach(button => {
        button.onclick = async () => {
            const code = button.closest("figure").querySelector("code");
            try {
                await navigator.clipboard.writeText(code.textContent);
                button.textContent = "复制成功";
            } catch {
                const range = document.createRange();
                range.selectNodeContents(code);
                getSelection().removeAllRanges();
                getSelection().addRange(range);
                button.textContent = "已选择代码";
            }
            setTimeout(() => { button.textContent = "复制代码"; }, 1400);
        };
    });

    const input = byId("search"), panel = byId("results");
    const records = (window.VELO_DOCS || []).map(hit => {
        const full = hit.kind === "module" ? hit.module : hit.module + "." + hit.name;
        return { ...hit, full, key: full.toLowerCase(),
            words: [full, hit.kind, hit.signature, hit.docs, hit.file].join(" ").toLowerCase() };
    });
    let selected = -1;
    function close() {
        panel.hidden = true;
        input.setAttribute("aria-expanded", "false");
        input.removeAttribute("aria-activedescendant");
    }
    function select(index) {
        const rows = panel.querySelectorAll("a");
        if (!rows.length) return;
        selected = (index + rows.length) % rows.length;
        rows.forEach((row, i) => row.setAttribute("aria-selected", String(i === selected)));
        input.setAttribute("aria-activedescendant", rows[selected].id);
        rows[selected].scrollIntoView({ block: "nearest" });
    }
    function search() {
        const query = input.value.trim().toLowerCase();
        if (!query) return close();
        const words = query.split(/\s+/);
        const rank = item => item.name.toLowerCase() === query ? 0 :
            item.key === query ? 1 : item.name.toLowerCase().startsWith(query) ? 2 :
            item.key.includes(query) ? 3 : 4;
        const found = records.filter(item => words.every(w => item.words.includes(w)));
        found.sort((a,b) => rank(a) - rank(b));
        panel.replaceChildren();
        const info = document.createElement("small");
        info.textContent = found.length ? found.length + " 条结果" : "未找到匹配的接口";
        panel.append(info);
        selected = -1;
        found.forEach((item, i) => {
            const link = document.createElement("a");
            link.href = item.url;
            link.id = "result-" + i;
            link.setAttribute("role", "option");
            link.textContent = item.full;
            const detail = document.createElement("small");
            detail.textContent = item.kind + " · " + (item.signature || item.docs || item.file);
            link.append(detail);
            panel.append(link);
        });
        panel.hidden = false;
        input.setAttribute("aria-expanded", "true");
        panel.scrollTop = 0;
    }
    input.addEventListener("input", search);
    input.addEventListener("focus", search);
    panel.addEventListener("click", close);
    document.addEventListener("click", e => {
        if (!e.target.closest(".search")) close();
        if (!e.target.closest("#nav,#menu")) {
            nav.classList.remove("expanded");
            menu.setAttribute("aria-expanded", "false");
        }
    });
    document.addEventListener("keydown", e => {
        if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
            e.preventDefault();
            input.focus();
            input.select();
        } else if (e.key === "Escape") {
            input.blur();
            close();
        } else if (e.target === input && !panel.hidden && !e.isComposing) {
            if (e.key === "Enter") panel.querySelectorAll("a")[Math.max(0,selected)]?.click();
            if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                e.preventDefault();
                select(selected < 0 ? (e.key === "ArrowUp" ? -1 : 0) : selected + (e.key === "ArrowUp" ? -1 : 1));
            }
        }
    });
})();
