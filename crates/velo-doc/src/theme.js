(() => {
    let mode;
    try { mode = localStorage.getItem("velo.docs.theme"); } catch {}
    document.documentElement.dataset.theme = mode || (matchMedia("(prefers-color-scheme:dark)").matches ? "dark" : "light");
})();
