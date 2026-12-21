import * as vscode from "vscode";
import * as path from "node:path";
import { statSync } from "node:fs";
import { homedir } from "node:os";
import { LanguageClient } from "vscode-languageclient/node";
import { registerCompilerCommands } from "./commands";
import { registerDebugTools } from "./debug";

let client: LanguageClient | undefined;
const watchers: vscode.FileSystemWatcher[] = [];
let pending = Promise.resolve();

async function newFile(): Promise<void> {
    const document = await vscode.workspace.openTextDocument({
        language: "velo",
        content: 'fn main():\n    print("Hello, Velo!")\n'
    });
    await vscode.window.showTextDocument(document, { preview: false });
}

async function saveForRun(doc: vscode.TextDocument): Promise<vscode.Uri | undefined> {
    if (doc.isUntitled) {
        // Older VS Code releases don't expose the URI chosen in the Save As dialog.
        // Never fall back to an unrelated editor that gained focus while saving.
        const workspace: typeof vscode.workspace & {
            save?(uri: vscode.Uri): Thenable<vscode.Uri | undefined>;
        } = vscode.workspace;
        if (workspace.save) {
            return workspace.save(doc.uri);
        }
        void vscode.window.showInformationMessage("Save this file as a .vl file before running it.");
        return;
    }
    if (doc.isDirty && !(await doc.save())) {
        return;
    }
    if (!doc.isDirty && !doc.isClosed) {
        return doc.uri;
    }
}

function findCli(uri: vscode.Uri): string {
    const config = vscode.workspace.getConfiguration("velo", uri);
    const cli = config.get<string>("cliPath")?.trim() || "velo";
    if (path.isAbsolute(cli)) {
        return cli;
    }
    // A process task in an empty window may not resolve bare executable names.
    // Search only absolute PATH entries, never the directory containing the source.
    const name = process.platform === "win32" && !path.extname(cli) ? cli + ".exe" : cli;
    const directories = (process.env.PATH ?? "").split(path.delimiter);
    const server = config.get<string>("serverPath")?.trim();
    if (server && path.isAbsolute(server) && cli === "velo") {
        // A configured toolchain must take precedence over an older PATH install.
        directories.unshift(path.dirname(server));
    }
    for (const entry of directories) {
        const directory = entry.replace(/^"|"$/g, "");
        if (path.isAbsolute(directory)) {
            const candidate = path.join(directory, name);
            if (statSync(candidate, { throwIfNoEntry: false })?.isFile()) {
                return candidate;
            }
        }
    }
    throw new Error(`Cannot locate ${name} on PATH.`);
}

function fileExecution(cli: string, file: string): vscode.ProcessExecution {
    const cwd = path.dirname(file);
    if (vscode.workspace.workspaceFolders?.length) {
        return new vscode.ProcessExecution(cli, ["run", file], { cwd });
    }
    // With no workspace VS Code starts terminals in the user's home directory.
    // Change directories after launch. Never interpolate a filename into shell code.
    if (process.platform === "win32") {
        const shell = path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
        const script = [
            "$ErrorActionPreference = 'Stop'",
            "Set-Location -LiteralPath $env:VELO_RUN_DIR",
            "& $env:VELO_RUN_CLI run $env:VELO_RUN_FILE",
            "exit $LASTEXITCODE"
        ].join("; ");
        return new vscode.ProcessExecution(shell, ["-NoLogo", "-NoProfile", "-Command", script], {
            cwd: homedir(),
            env: { VELO_RUN_CLI: cli, VELO_RUN_FILE: file, VELO_RUN_DIR: cwd }
        });
    }
    return new vscode.ProcessExecution("/bin/sh", [
        "-c", 'cd "$1" && exec "$2" run "$3"', "velo", cwd, cli, file
    ], { cwd: homedir() });
}

async function runFile(resource?: vscode.Uri): Promise<void> {
    if (!vscode.workspace.isTrusted) {
        void vscode.window.showWarningMessage("Running Velo files requires workspace trust.");
        return;
    }
    const doc = resource
        ? vscode.workspace.textDocuments.find(d => d.uri.toString() === resource.toString())
        : vscode.window.activeTextEditor?.document;
    if (!doc || (doc.uri.scheme !== "file" && !doc.isUntitled)
        || (doc.isUntitled ? doc.languageId !== "velo" : !/\.vl$/i.test(doc.uri.fsPath))) {
        void vscode.window.showInformationMessage("Open a local .vl file to run it.");
        return;
    }
    try {
        const uri = await saveForRun(doc);
        if (!uri) {
            return;
        }
        if (uri.scheme !== "file" || !/\.vl$/i.test(uri.fsPath)) {
            void vscode.window.showInformationMessage("Save the Velo file with a .vl extension.");
            return;
        }
        const cli = findCli(uri);
        const task = new vscode.Task(
            { type: "velo", file: uri.fsPath },
            vscode.workspace.getWorkspaceFolder(uri) ?? vscode.TaskScope.Workspace,
            path.basename(uri.fsPath), "Velo", fileExecution(cli, uri.fsPath), []
        );
        task.presentationOptions = {
            reveal: vscode.TaskRevealKind.Always, focus: true,
            panel: vscode.TaskPanelKind.Dedicated, clear: true,
            echo: false, close: false, showReuseMessage: false
        };
        await vscode.tasks.executeTask(task);
    } catch (error) {
        void vscode.window.showErrorMessage(`Could not run Velo. Check velo.cliPath and the file. ${String(error)}`);
    }
}

async function stop(): Promise<void> {
    const previous = client;
    client = undefined;
    // vscode-languageclient disposes its event listeners, not the supplied watchers.
    for (const watcher of watchers.splice(0)) watcher.dispose();
    await previous?.dispose();
}

export function activate(context: vscode.ExtensionContext): Promise<void> {
    const output = vscode.window.createOutputChannel("Velo");
    context.subscriptions.push(output);
    registerCompilerCommands(context, output, findCli, saveForRun);
    registerDebugTools(context, output, findCli, saveForRun);

    function restart(): Promise<void> {
        // Serialize configuration changes so only one server owns the documents.
        pending = pending.then(async () => {
            await stop();
            if (!vscode.workspace.isTrusted) {
                return;
            }
            const config = vscode.workspace.getConfiguration("velo");
            let command = config.get<string>("serverPath")?.trim() || "velo-lsp";
            const cli = config.get<string>("cliPath")?.trim();
            if (command === "velo-lsp" && cli && path.isAbsolute(cli)) {
                const sibling = path.join(path.dirname(cli), process.platform === "win32" ? "velo-lsp.exe" : "velo-lsp");
                if (statSync(sibling, { throwIfNoEntry: false })?.isFile()) command = sibling;
            }
            const formatterPath = config.get<string>("formatterPath")?.trim();
            for (const glob of ["**/*.vl", "**/*.vlh", "**/velo.toml"]) {
                watchers.push(vscode.workspace.createFileSystemWatcher(glob));
            }
            // The executable form uses stdio by default, with no extra flags.
            client = new LanguageClient("velo", "Velo", { command }, {
                documentSelector: [
                    { language: "velo", scheme: "file" },
                    { language: "velo", scheme: "untitled" }
                ],
                synchronize: { fileEvents: watchers },
                initializationOptions: {
                    debounceMs: config.get<number>("debounceMs") ?? 150,
                    ...(formatterPath ? { formatterPath } : {})
                },
                outputChannel: output
            });
            await client.start();
        }).catch(async (error: unknown) => {
            await stop().catch(disposeError => output.appendLine(String(disposeError)));
            output.appendLine(String(error));
            void vscode.window.showErrorMessage(
                "Velo language server failed to start. Check velo.serverPath and the Velo output channel.",
                "Open Settings"
            ).then(choice => {
                if (choice) {
                    void vscode.commands.executeCommand("workbench.action.openSettings", "velo.serverPath");
                }
            });
        });
        return pending;
    }

    context.subscriptions.push(
        vscode.commands.registerCommand("velo.runFile", runFile),
        vscode.commands.registerCommand("velo.newFile", newFile),
        vscode.commands.registerCommand("velo.restartServer", restart),
        vscode.workspace.onDidGrantWorkspaceTrust(restart),
        vscode.workspace.onDidChangeConfiguration(event => {
            if (["velo.serverPath", "velo.cliPath", "velo.formatterPath", "velo.debounceMs"].some(key => event.affectsConfiguration(key))) {
                void restart();
            }
        })
    );
    return restart();
}

export async function deactivate(): Promise<void> {
    await pending;
    await stop();
}
