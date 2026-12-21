const assert = require("node:assert/strict");
const { test } = require("node:test");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const extensionSource = fs.readFileSync(require.resolve("../out/extension.js"), "utf8");

test("Run Velo File contributes a trusted play button to editor navigation", () => {
    const { contributes, capabilities } = require("../package.json");
    const command = contributes.commands.find(c => c.command === "velo.runFile");
    assert.equal(command.icon, "$(play)");
    assert.equal(command.enablement, "isWorkspaceTrusted");
    assert.ok(capabilities.untrustedWorkspaces.restrictedConfigurations.includes("velo.cliPath"));
    const item = contributes.menus["editor/title"].find(c => c.command === command.command);
    assert.match(item.group, /^navigation/);
    assert.match(item.when, /resourceLangId == velo/);
    assert.match(item.when, /resourceExtname == \.vl/);
});

const uri = (fsPath, scheme = "file") => ({ fsPath, scheme, toString: () => scheme + ":" + fsPath });
async function fixture(platform = "win32") {
    const win = platform === "win32";
    const paths = win ? path.win32 : path.posix;
    const home = win ? "C:\\Users\\User" : "/home/user";
    const file = uri(paths.join(home, "练习 & tests", "a $b; 'quoted'.vl"));
    const cli = paths.join(home, "My Tools", win ? "velo.exe" : "velo");
    const doc = { languageId: "velo", uri: file, isDirty: false, isUntitled: false };
    const calls = [];
    const commands = {};
    const messages = [];
    const config = { cliPath: cli };
    const show = message => messages.push(message);
    const host = {
        window: {
            activeTextEditor: { document: doc },
            createOutputChannel: () => ({}),
            showInformationMessage: show, showWarningMessage: show, showErrorMessage: show
        },
        workspace: {
            isTrusted: false,
            textDocuments: [doc],
            getConfiguration: () => ({ get: key => config[key] }),
            getWorkspaceFolder: () => host.workspace.workspaceFolders?.[0],
            onDidGrantWorkspaceTrust() {}, onDidChangeConfiguration() {}
        },
        commands: { registerCommand: (id, run) => { commands[id] = run; } },
        tasks: { executeTask: async task => { calls.push(task); } },
        TaskScope: { Workspace: 2 },
        TaskRevealKind: { Always: 1 },
        TaskPanelKind: { Dedicated: 2 },
        ProcessExecution: class {
            constructor(process, args, options) { Object.assign(this, { process, args, options }); }
        },
        Task: class {
            constructor(definition, scope, name, source, execution) {
                Object.assign(this, { definition, scope, name, source, execution });
            }
        }
    };
    const modules = {
        "./commands": { registerCompilerCommands() {} },
        "./debug": { registerDebugTools() {} },
        vscode: host, "node:path": paths, "node:fs": fs, "node:os": { homedir: () => home },
        "vscode-languageclient/node": {}
    };
    const extension = {};
    vm.runInNewContext(extensionSource, {
        exports: extension, require: key => modules[key], process: { platform, env: {} }
    });
    await extension.activate({ subscriptions: [] });
    host.workspace.isTrusted = true;
    return { host, home, cli, file, doc, calls, messages, config, run: commands["velo.runFile"] };
}

test("single-file Windows input uses the integrated terminal and literal path arguments", async () => {
    const { run, cli, file, home, doc, calls } = await fixture();
    doc.isDirty = true;
    doc.save = async () => {
        assert.equal(calls.length, 0);
        doc.isDirty = false;
        return true;
    };
    await run(file);
    assert.equal(calls.length, 1);
    const { execution: { options, args }, presentationOptions: panel } = calls[0];
    assert.equal(options.cwd, home);
    assert.equal(options.env.VELO_RUN_FILE, file.fsPath);
    assert.equal(options.env.VELO_RUN_CLI, cli);
    assert.equal(options.env.VELO_RUN_DIR, path.win32.dirname(file.fsPath));
    assert.ok(!args.join(" ").includes(file.fsPath));
    assert.ok(panel.focus && panel.reveal && !panel.close);
});

test("POSIX filename is separate from the script and workspace runs avoid the shell", async () => {
    const { run, cli, host, file, calls } = await fixture("linux");
    await run();
    const empty = calls[0].execution;
    assert.equal(empty.process, "/bin/sh");
    assert.equal(empty.args.at(-1), file.fsPath);
    assert.ok(!empty.args[1].includes(file.fsPath));
    host.workspace.workspaceFolders = [{ name: "project" }];
    await run();
    const workspace = calls[1].execution;
    assert.equal(workspace.process, cli);
    assert.deepEqual([...workspace.args], ["run", file.fsPath]);
    assert.equal(workspace.options.cwd, path.posix.dirname(file.fsPath));
});

test("trust, language and canceled saves prevent unintended launches", async () => {
    const { run, host, doc, file, calls } = await fixture();
    host.workspace.isTrusted = false;
    await run();
    host.workspace.isTrusted = true;
    doc.uri = uri("test.txt");
    await run();
    doc.uri = file;
    doc.isDirty = true;
    doc.save = async () => false;
    await run();
    doc.isUntitled = true;
    doc.uri = uri("Untitled-1", "untitled");
    host.workspace.save = async () => undefined;
    await run();
    assert.equal(calls.length, 0);
    host.workspace.save = async () => file;
    await run();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].definition.file, file.fsPath);
});
