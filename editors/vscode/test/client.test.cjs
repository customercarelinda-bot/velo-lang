const assert = require("node:assert/strict");
const { test } = require("node:test");
const fs = require("node:fs");
const vm = require("node:vm");

test("new Velo files are available in the command palette and New File picker", () => {
    const { contributes } = require("../package.json");
    const action = contributes.commands.find(item => item.command === "velo.newFile");
    assert.match(action.title, /Velo.*\.vl/);
    assert.equal(action.enablement, undefined);
    assert.ok(contributes.menus.newFile.some(item => item.command === action.command));
});

// Run the compiled entry against a minimal extension host without changing the
// developer's installed extensions, settings, or workspace trust.
test("workspace trust gates stdio launches and path changes restart once", async () => {
    const config = {};
    const events = [];
    const watched = new Set();
    const diagnostics = [];
    const commands = {};
    let change, grant;
    const editors = [];
    const host = {
        window: {
            createOutputChannel: () => ({ appendLine: message => diagnostics.push(message) }),
            showErrorMessage: async () => undefined,
            showTextDocument: async (doc, options) => {
                assert.equal(options.preview, false);
                editors.push(doc);
            }
        },
        commands: { registerCommand: (id, callback) => { commands[id] = callback; } },
        workspace: {
            isTrusted: false,
            createFileSystemWatcher(glob) {
                assert.ok(!watched.has(glob), "duplicate watcher for " + glob);
                watched.add(glob);
                return { glob, dispose: () => assert.ok(watched.delete(glob)) };
            },
            openTextDocument: async ({ language, content }) => ({ language, content }),
            getConfiguration: section => {
                assert.equal(section, "velo");
                return { get: key => config[key] };
            },
            onDidGrantWorkspaceTrust: callback => { grant = callback; },
            onDidChangeConfiguration: callback => { change = callback; }
        }
    };
    class LanguageClient {
        constructor(id, name, server, options) {
            assert.equal(id, "velo");
            assert.equal(name, "Velo");
            assert.equal(server.args, undefined);
            assert.ok(options.documentSelector.some(d => d.language === "velo" && d.scheme === "file"));
            assert.ok(options.documentSelector.some(d => d.language === "velo" && d.scheme === "untitled"));
            assert.deepEqual(Array.from(options.synchronize.fileEvents, watcher => watcher.glob),
                ["**/*.vl", "**/*.vlh", "**/velo.toml"]);
            this.server = server;
            this.options = options;
        }
        async start() {
            if (this.server.command === "missing") throw new Error("server missing");
            events.push(["start", this.server.command, this.options.initializationOptions.formatterPath, this.options.initializationOptions.debounceMs]);
        }
        async dispose() {
            events.push(["stop"]);
        }
    }
    const modules = {
        "./commands": { registerCompilerCommands() {} },
        "./debug": { registerDebugTools() {} },
        vscode: host, "node:path": require("node:path"), "node:os": require("node:os"),
        "node:fs": fs, "vscode-languageclient/node": { LanguageClient }
    };
    const extension = {};
    vm.runInNewContext(fs.readFileSync(require.resolve("../out/extension.js"), "utf8"), {
        exports: extension,
        require: name => modules[name]
    });

    await extension.activate({ subscriptions: [] });
    await commands["velo.newFile"]();
    assert.deepEqual(editors, [{ language: "velo", content: 'fn main():\n    print("Hello, Velo!")\n' }]);
    assert.deepEqual(events, []);
    assert.equal(watched.size, 0);
    host.workspace.isTrusted = true;
    await grant();
    assert.equal(watched.size, 3);
    assert.deepEqual(events, [["start", "velo-lsp", undefined, 150]]);
    change({ affectsConfiguration: () => false });
    config.serverPath = "/tools/Velo IDE/velo-lsp";
    config.formatterPath = "/tools/Velo IDE/velo";
    config.debounceMs = 0;
    change({ affectsConfiguration: key => key === "velo.serverPath" });
    await commands["velo.restartServer"]();
    await extension.deactivate();
    assert.equal(watched.size, 0);
    const configured = ["start", config.serverPath, config.formatterPath, 0];
    assert.deepEqual(events.slice(1), [["stop"], configured, ["stop"], configured, ["stop"]]);
    config.serverPath = "missing";
    await commands["velo.restartServer"]();
    assert.equal(watched.size, 0);
    assert.deepEqual(diagnostics, ["Error: server missing"]);
});
