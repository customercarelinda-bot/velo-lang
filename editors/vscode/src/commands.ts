import * as vscode from "vscode";
import * as path from "node:path";
import * as fs from "node:fs/promises";
import { tmpdir } from "node:os";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { functionAt, selectAssembly } from "./assembly";
import { docLink, previewHtml } from "./docsPreview";

async function isFile(file: string): Promise<boolean> {
    return fs.stat(file).then(stat => stat.isFile(), () => false);
}

function* ancestors(folder: string, limit?: string): Iterable<string> {
    for (;;) {
        yield folder;
        const parent = path.dirname(folder);
        if (parent === folder || folder === limit) break;
        folder = parent;
    }
}

async function previewDocs(directory: string): Promise<void> {
    const index = await fs.readFile(path.join(directory, "index.html"), "utf8");
    const panel = vscode.window.createWebviewPanel("velo.doc", "Velo · API 文档", vscode.ViewColumn.Beside,
        { enableScripts: true, localResourceRoots: [vscode.Uri.file(directory)] });
    const view = panel.webview;
    function display(html: string, anchor = ""): void {
        view.html = previewHtml(html, view.cspSource,
            file => view.asWebviewUri(vscode.Uri.file(path.join(directory, file))).toString(), anchor);
    }
    const listener = view.onDidReceiveMessage(async message => {
        const link = docLink(message);
        if (!link) return;
        try {
            display(await fs.readFile(path.join(directory, link.page), "utf8"), link.anchor);
        } catch {
            void vscode.window.showErrorMessage("无法读取文档页面，请重新生成 Velo API 文档。");
        }
    });
    panel.onDidDispose(() => listener.dispose());
    display(index);
}

async function buildAssembly(cli: string, file: string, source: string, line: number): Promise<string> {
    let input = file;
    let cwd = path.dirname(file);
    // A module may require siblings or a .vlh declaration from the project's entry point.
    if (!/^(?:(?:pub|async)\s+)*fn\s+main\s*\(/m.test(source)) {
        for (const dir of ancestors(cwd)) {
            if (await isFile(path.join(dir, "velo.toml"))) {
                input = cwd = dir;
                break;
            }
        }
    }

    const directory = await fs.mkdtemp(path.join(tmpdir(), "velo-asm-"));
    try {
        const binary = path.join(directory, process.platform === "win32" ? "preview.exe" : "preview");
        await promisify(execFile)(cli, [
            "build", input, "-O3", "-C", "target-cpu=native", "--emit-asm",
            "--no-pch", "--color", "never", "-o", binary
        ], { cwd, windowsHide: true, timeout: 120_000, maxBuffer: 4 * 1024 * 1024 });
        const listing = await fs.readFile(path.join(directory, "preview.s"), "utf8");
        return selectAssembly(listing, file, line, cwd)
            || selectAssembly(listing, await fs.realpath(file), line, cwd);
    } finally {
        await fs.rm(directory, { recursive: true, force: true, maxRetries: 3 });
    }
}

async function benchmarkRoot(uri: vscode.Uri | undefined, setting: string): Promise<string> {
    const fileDir = uri?.scheme === "file" ? path.dirname(uri.fsPath) : undefined;
    const folder = uri && vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath;
    const folders = vscode.workspace.workspaceFolders?.map(f => f.uri.fsPath) ?? [];
    const candidates = new Set<string>();
    if (setting) {
        const base = folder ?? fileDir ?? folders[0];
        if (!base && !path.isAbsolute(setting)) throw new Error("请将 velo.benchmarkRoot 设为绝对路径。");
        candidates.add(path.resolve(base ?? "", setting.replace(/^\$\{workspaceFolder\}/, () => base!)));
    } else {
        if (fileDir) {
            for (const dir of ancestors(fileDir, folder)) {
                candidates.add(path.join(dir, "benchmarks"));
                candidates.add(dir);
            }
        }
        for (const dir of folders) {
            candidates.add(path.join(dir, "benchmarks"));
            candidates.add(dir);
        }
    }
    for (const candidate of candidates) {
        if (await isFile(path.join(candidate, "suite", "outputs.md5"))) return candidate;
    }
    throw new Error("未找到基准套件。请将 velo.benchmarkRoot 设为含 suite/outputs.md5 的 benchmarks 目录。");
}

export function registerCompilerCommands(
    context: vscode.ExtensionContext,
    output: vscode.OutputChannel,
    findCli: (uri: vscode.Uri) => string,
    save: (doc: vscode.TextDocument) => Promise<vscode.Uri | undefined>
): void {
    const previews = new Map<string, string>();
    let sequence = 0;

    async function generate(kind: "doc" | "wasm", resource?: vscode.Uri): Promise<vscode.Uri | undefined> {
        if (!vscode.workspace.isTrusted) {
            void vscode.window.showWarningMessage("请先信任工作区，再运行 Velo 编译器。");
            return;
        }
        const doc = resource
            ? vscode.workspace.textDocuments.find(d => d.uri.toString() === resource.toString())
            : vscode.window.activeTextEditor?.document;
        const docs = kind === "doc";
        const valid = docs ? /\.vlh?$/i : /\.vl$/i;
        if (!doc || doc.languageId !== "velo" || (!doc.isUntitled && !valid.test(doc.uri.fsPath))) {
            void vscode.window.showInformationMessage(docs ? "请打开本地 .vl 或 .vlh 文件。" : "请打开本地 .vl 文件。");
            return;
        }
        const title = docs ? "生成 API 文档" : "编译为 WebAssembly";
        try {
            const uri = await save(doc);
            if (!uri || uri.scheme !== "file" || !valid.test(uri.fsPath)) return;
            const cli = findCli(uri);
            let input = uri.fsPath;
            let root = path.dirname(input);
            for (const dir of ancestors(root, vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath)) {
                if (await isFile(path.join(dir, "velo.toml"))) {
                    root = dir;
                    if (docs) input = root;
                    break;
                }
            }
            const folder = path.join(root, "target", kind);
            const result = path.join(folder, docs ? "index.html" : path.parse(input).name + ".wasm");
            const args = docs
                ? ["doc", input, "-o", folder]
                : ["build", input, "--target", "wasm32-wasi", "--emit-web-glue", "-o", result];
            await vscode.window.withProgress({
                location: vscode.ProgressLocation.Notification, title: "Velo 正在" + title, cancellable: true
            }, async (_, token) => {
                const cancel = new AbortController();
                const subscription = token.onCancellationRequested(() => cancel.abort());
                try {
                    await fs.mkdir(folder, { recursive: true });
                    const run = await promisify(execFile)(cli, [...args, "--color", "never"],
                        { cwd: root, windowsHide: true, signal: cancel.signal, maxBuffer: 8 * 1024 * 1024 });
                    output.append(run.stdout);
                    output.append(run.stderr);
                    if (!await isFile(result)) throw new Error("未找到生成文件 " + result);
                } finally {
                    subscription.dispose();
                }
            });
            const artifact = vscode.Uri.file(result);
            if (docs) {
                await previewDocs(folder);
            } else {
                void vscode.window.showInformationMessage("已生成 " + result, "显示文件", "浏览器预览").then(choice => {
                    if (choice === "显示文件") void vscode.commands.executeCommand("revealFileInOS", artifact);
                    if (choice === "浏览器预览") void vscode.env.openExternal(vscode.Uri.file(result.replace(/\.wasm$/, ".html")));
                });
            }
            return artifact;
        } catch (error) {
            if ((error as Error).name === "AbortError") return;
            output.appendLine(String(error));
            output.show(true);
            void vscode.window.showErrorMessage("Velo " + title + "失败，请查看 Velo 输出。");
        }
    }

    async function preview(resource?: vscode.Uri): Promise<vscode.Uri | undefined> {
        if (!vscode.workspace.isTrusted) {
            void vscode.window.showWarningMessage("请在受信任的工作区中预览 Velo 汇编。");
            return;
        }
        const active = vscode.window.activeTextEditor;
        const editor = resource && active?.document.uri.toString() !== resource.toString()
            ? vscode.window.visibleTextEditors.find(e => e.document.uri.toString() === resource.toString())
            : active;
        const current = editor?.document;
        if (!editor || !current || (current.isUntitled ? current.languageId !== "velo"
            : current.uri.scheme !== "file" || !/\.vl$/i.test(current.uri.fsPath))) {
            void vscode.window.showInformationMessage("请将光标放在本地 .vl 文件的函数实现中。");
            return;
        }

        try {
            const uri = await save(current);
            if (!uri) return;
            if (uri.scheme !== "file" || !/\.vl$/i.test(uri.fsPath)) {
                void vscode.window.showInformationMessage("请先将文件保存为 .vl。");
                return;
            }
            const doc = current.isUntitled ? await vscode.workspace.openTextDocument(uri) : current;
            const source = doc.getText();
            const version = doc.version;
            const fn = functionAt(source, editor.selection.active.line);
            if (!fn) {
                void vscode.window.showInformationMessage("请将光标放在需要预览的函数内。");
                return;
            }
            const cli = findCli(uri);
            const content = await vscode.window.withProgress({
                location: vscode.ProgressLocation.Notification,
                title: "Velo 正在编译 " + fn.name + " 的原生汇编…"
            }, () => buildAssembly(cli, uri.fsPath, source, fn.line));
            if (doc.version !== version || doc.isClosed) {
                void vscode.window.showInformationMessage("编译时源文件已更改或关闭，请重新预览。");
                return;
            }
            if (!content) {
                void vscode.window.showInformationMessage(
                    "未生成 " + fn.name + " 的独立汇编。请检查项目入口是否引用了该实现，以及泛型是否已实例化。"
                );
                return;
            }
            const view = vscode.Uri.from({
                scheme: "velo-assembly", path: "/" + fn.name + ".s", query: String(++sequence)
            });
            previews.set(view.toString(), content + "\n");
            try {
                const document = await vscode.workspace.openTextDocument(view);
                await vscode.window.showTextDocument(document, { viewColumn: vscode.ViewColumn.Beside, preview: true });
                return view;
            } catch (error) {
                previews.delete(view.toString());
                throw error;
            }
        } catch (error) {
            output.appendLine(String(error));
            output.show(true);
            void vscode.window.showErrorMessage("Velo 汇编预览失败，请检查 velo.cliPath 和“Velo”输出中的编译诊断。");
        }
    }

    async function compare(resource?: vscode.Uri): Promise<vscode.TaskExecution | undefined> {
        if (!vscode.workspace.isTrusted) {
            void vscode.window.showWarningMessage("请在受信任的工作区中运行 Velo 性能基准。");
            return;
        }
        try {
            const uri = resource ?? vscode.window.activeTextEditor?.document.uri;
            const config = vscode.workspace.getConfiguration("velo", uri);
            const root = await benchmarkRoot(uri, config.get<string>("benchmarkRoot")?.trim() ?? "");
            const args = ["bench", "--compare-cpp", "--root", root];
            if (config.get<boolean>("benchmarkQuick")) args.push("--quick");
            const target = uri ?? vscode.Uri.file(root);
            const execution = new vscode.ProcessExecution(findCli(target), args, { cwd: path.dirname(root) });
            const task = new vscode.Task(
                { type: "velo", file: root, operation: "bench" },
                vscode.workspace.getWorkspaceFolder(target) ?? vscode.TaskScope.Workspace,
                "运行性能基准对比", "Velo", execution, []
            );
            task.presentationOptions = {
                reveal: vscode.TaskRevealKind.Always, focus: true, panel: vscode.TaskPanelKind.Dedicated,
                clear: true, close: false, showReuseMessage: false
            };
            return await vscode.tasks.executeTask(task);
        } catch (error) {
            void vscode.window.showErrorMessage("Velo 无法启动性能基准对比。 " + String(error));
        }
    }

    context.subscriptions.push(
        vscode.workspace.registerTextDocumentContentProvider("velo-assembly", {
            provideTextDocumentContent: uri => previews.get(uri.toString())
        }),
        vscode.workspace.onDidCloseTextDocument(doc => previews.delete(doc.uri.toString())),
        vscode.tasks.onDidEndTaskProcess(({ execution, exitCode }) => {
            const { type, operation } = execution.task.definition;
            if (type === "velo" && operation === "bench" && exitCode) {
                void vscode.window.showErrorMessage(
                    "Velo 性能基准对比失败，退出码 " + exitCode + "。请查看集成终端中的诊断。"
                );
            }
        }),
        vscode.commands.registerCommand("velo.doc", resource => generate("doc", resource)),
        vscode.commands.registerCommand("velo.buildWasm", resource => generate("wasm", resource)),
        vscode.commands.registerCommand("velo.previewAssembly", preview),
        vscode.commands.registerCommand("velo.compareBenchmarks", compare)
    );
}
