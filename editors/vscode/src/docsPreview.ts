import { randomBytes } from "node:crypto";

// velo-doc emits a flat site. Only accept its page slugs and fragment grammar
// from the webview, never absolute URLs, file paths or user-supplied commands.
export function docLink(message: unknown): { page: string; anchor: string } | undefined {
    if (typeof message !== "string") return;
    const link = /^((?:index|module-[\w.-]+)\.html)(?:#([\w.-]+))?$/.exec(message);
    if (link) return { page: link[1]!, anchor: link[2] ?? "" };
}

export function previewHtml(
    html: string, cspSource: string, local: (file: string) => string, anchor: string
): string {
    const nonce = randomBytes(18).toString("base64");
    const policy = `default-src 'none'; img-src ${cspSource}; style-src ${cspSource}; script-src 'nonce-${nonce}'`;
    // Intercept both static module links and search hits created by site.js.
    // A webview cannot navigate directly to another HTML file on disk.
    const bridge = `<script nonce="${nonce}">
    (() => {
        const host = acquireVsCodeApi();
        document.addEventListener("click", event => {
            const href = event.target.closest("a")?.getAttribute("href");
            if (!href) return;
            event.preventDefault();
            if (href.startsWith("#")) document.getElementById(href.slice(1))?.scrollIntoView();
            else host.postMessage(href);
        });
        window.addEventListener("load", () => document.getElementById(${JSON.stringify(anchor)})?.scrollIntoView());
    })();
    </script>`;
    return html
        .replace("<head>", () => `<head><meta http-equiv="Content-Security-Policy" content="${policy}">`)
        .replace(/(src|href)="(velo\.svg|style\.css|(?:theme|search_index|site)\.js)"/g,
            (_, attr, file) => `${attr}="${local(file)}"${file.endsWith(".js") ? ' nonce="' + nonce + '"' : ''}`)
        .replace("</body>", () => bridge + "</body>");
}
