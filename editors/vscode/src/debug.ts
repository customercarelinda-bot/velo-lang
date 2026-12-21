import * as vscode from "vscode";
import * as path from "node:path";
import * as fs from "node:fs/promises";
import { tmpdir } from "node:os";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

export function registerDebugTools(
    context: vscode.ExtensionContext,
    output: vscode.OutputChannel,
    findCli: (uri: vscode.Uri) => string,
    save: (doc: vscode.TextDocument) => Promise<vscode.Uri | undefined>
): void {
    context.subscriptions.push(
        vscode.commands.registerCommand("velo.debugFile", async (action?: vscode.Uri | { useLaunchConfig: boolean }) => {
            if (!vscode.workspace.isTrusted) {
                void vscode.window.showWarningMessage("请先信任工作区，再启动 Velo 调试器。");
                return false;
            }
            const doc = action instanceof vscode.Uri
                ? vscode.workspace.textDocuments.find(d => d.uri.toString() === action.toString())
                : vscode.window.activeTextEditor?.document;
            if (!doc || doc.languageId !== "velo" || (!doc.isUntitled && !/\.vl$/i.test(doc.uri.fsPath))) {
                void vscode.window.showInformationMessage("请打开本地 .vl 文件进行调试。");
                return false;
            }
            // Keep the selected debugger, arguments and stdinFile for users of launch.json.
            if (action && "useLaunchConfig" in action && action.useLaunchConfig) {
                const launches = vscode.workspace.getConfiguration("launch", doc.uri)
                    .get<vscode.DebugConfiguration[]>("configurations");
                if (launches?.some(item => item.type === "velo")) {
                    return vscode.commands.executeCommand("workbench.action.debug.start");
                }
            }
            const uri = await save(doc);
            if (!uri || uri.scheme !== "file" || !/\.vl$/i.test(uri.fsPath)) return false;
            return vscode.debug.startDebugging(vscode.workspace.getWorkspaceFolder(uri), {
                type: "velo", request: "launch", name: "Velo: " + path.basename(uri.fsPath),
                program: uri.fsPath, cwd: path.dirname(uri.fsPath)
            });
        }),
        vscode.debug.registerDebugConfigurationProvider("velo", {
            async resolveDebugConfiguration(folder, config) {
                if (!vscode.workspace.isTrusted) {
                    void vscode.window.showWarningMessage("请先信任工作区，再启动 Velo 调试器。");
                    return undefined;
                }
                let uri = folder?.uri;
                const doc = vscode.window.activeTextEditor?.document;
                if (!config.program || config.program === "${file}") {
                    if (!doc || doc.languageId !== "velo") return undefined;
                    uri = await save(doc);
                    if (!uri || uri.scheme !== "file" || !/\.vl$/i.test(uri.fsPath)) return undefined;
                    config.program = uri.fsPath;
                    config.cwd ??= path.dirname(uri.fsPath);
                }
                config.type = "velo";
                config.name ??= "Velo";
                config.request ??= "launch";
                config.veloPath ??= findCli(uri ?? vscode.Uri.file(config.program));
                return config;
            }
        }),
        vscode.debug.registerDebugAdapterDescriptorFactory("velo", {
            createDebugAdapterDescriptor(session) {
                if (!vscode.workspace.isTrusted) throw new Error("请先信任工作区。");
                const config = vscode.workspace.getConfiguration("velo", session.workspaceFolder?.uri);
                const adapter = config.get<string>("debugAdapterPath")?.trim() ||
                    path.join(path.dirname(session.configuration.veloPath),
                        process.platform === "win32" ? "velo-dap.exe" : "velo-dap");
                if (!path.isAbsolute(adapter)) throw new Error("请将 velo.debugAdapterPath 设置为绝对路径。");
                return new vscode.DebugAdapterExecutable(adapter, []);
            }
        }),
        vscode.commands.registerCommand("velo.profile", async (selection?: unknown) => {
            const doc = vscode.window.activeTextEditor?.document;
            if (!vscode.workspace.isTrusted || !doc || doc.languageId !== "velo") return;
            const uri = await save(doc);
            if (!uri || uri.scheme !== "file" || !/\.vl$/i.test(uri.fsPath)) return;
            const mode = selection === "sample" || selection === "instrument" ? { id: selection } : await vscode.window.showQuickPick([
                { label: "定时采样", description: "每毫秒观察一次活跃调用栈", id: "sample" },
                { label: "函数插桩", description: "记录每次函数调用", id: "instrument" }
            ], { placeHolder: "选择 Velo 性能剖析模式" });
            if (!mode) return;
            const dir = await fs.mkdtemp(path.join(tmpdir(), "velo-profile-"));
            const report = path.join(dir, "flamegraph.html");
            try {
                return await vscode.window.withProgress({
                    location: vscode.ProgressLocation.Notification, title: "Velo 正在采集调用栈", cancellable: true
                }, async (_, token) => {
                    const cancel = new AbortController();
                    const subscription = token.onCancellationRequested(() => cancel.abort());
                    try {
                        const run = promisify(execFile)(findCli(uri),
                            ["profile", uri.fsPath, "--mode", mode.id, "-o", report],
                            { cwd: path.dirname(uri.fsPath), signal: cancel.signal, windowsHide: true, maxBuffer: 8388608 });
                        // No terminal is attached. Readers should see EOF instead of waiting forever.
                        run.child.stdin?.end();
                        const result = await run;
                        output.append(result.stdout);
                        output.append(result.stderr);
                        const html = await fs.readFile(report, "utf8");
                        const panel = vscode.window.createWebviewPanel("velo.profile",
                            "Velo · " + path.basename(uri.fsPath), vscode.ViewColumn.Beside,
                            { enableScripts: true, localResourceRoots: [] });
                        panel.webview.html = html;
                        return true;
                    } finally {
                        subscription.dispose();
                    }
                });
            } catch (error) {
                if ((error as Error).name !== "AbortError") {
                    output.appendLine(String(error));
                    output.show(true);
                    void vscode.window.showErrorMessage("性能剖析失败，请查看 Velo 输出。");
                }
            } finally {
                await fs.rm(report, { force: true });
                await fs.rmdir(dir);
            }
        })
    );
}
