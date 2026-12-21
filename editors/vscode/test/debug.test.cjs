const assert = require("node:assert/strict");
const { test } = require("node:test");
const fs = require("node:fs");
const vm = require("node:vm");
const path = require("node:path");

test("Velo contributes breakpoints, F5 and a trusted profiler", () => {
    const pkg = require("../package.json");
    const d = pkg.contributes.debuggers.find(d => d.type === "velo");
    assert.ok(d.languages.includes("velo"));
    assert.equal(d.initialConfigurations[0].program, "$"+"{file}");
    assert.deepEqual(d.initialConfigurations, require("../templates/launch.json").configurations);
    assert.equal(d.configurationSnippets[0].body.program, "\\" + d.initialConfigurations[0].program);
    const binding = pkg.contributes.keybindings.find(b => b.command === "velo.debugFile");
    assert.equal(binding.key, "f5");
    assert.match(binding.when, /!inDebugMode/);
    assert.match(binding.when, /resourceExtname == \.vl/);
    for (const id of ["velo.doc", "velo.buildWasm", "velo.profile", "velo.debugFile"]) {
        assert.equal(pkg.contributes.commands.find(c => c.command === id).enablement, "isWorkspaceTrusted");
        assert.ok(pkg.contributes.menus.commandPalette.some(item => item.command === id));
    }
    assert.ok(pkg.contributes.breakpoints.some(b => b.language === "velo"));
    assert.equal(pkg.contributes.commands.find(c => c.command === "velo.profile").enablement, "isWorkspaceTrusted");
    assert.ok(pkg.capabilities.untrustedWorkspaces.restrictedConfigurations.includes("velo.debugAdapterPath"));
});

test("debug resolution honors trust, cancel and sibling tool paths", async () => {
    let provider, factory, adapter, canceled = false, saves = 0;
    const uri = { scheme: "file", fsPath: "C:\\学习\\hello world.vl" };
    const host = {
        workspace: { isTrusted: false, getConfiguration: () => ({get: () => adapter}) },
        window: { activeTextEditor: {document: {languageId:"velo"}}, showWarningMessage() {} },
        commands: {registerCommand() {}},
        debug: {
            registerDebugConfigurationProvider: (type,p) => { provider = p; },
            registerDebugAdapterDescriptorFactory: (type,f) => { factory = f; }
        },
        DebugAdapterExecutable: class { constructor(name) { this.command = name; } }
    };
    const extension={};
    vm.runInNewContext(fs.readFileSync(require.resolve("../out/debug.js"), "utf8"), {
        exports:extension, process:{platform:"win32"},
        require: name => name === "vscode" ? host : name === "node:path" ? path.win32 : require(name)
    });
    extension.registerDebugTools({subscriptions:[]},{},()=> "C:\\Velo tools\\velo.exe", async () => {
        saves++;
        return canceled ? undefined : uri;
    });
    const resolve=()=>provider.resolveDebugConfiguration(undefined,{});
    assert.equal(await resolve(),undefined);
    assert.equal(saves,0);
    host.workspace.isTrusted=true;
    canceled=true;
    assert.equal(await resolve(),undefined);
    canceled=false;
    const configuration = await resolve();
    assert.equal(configuration.program,uri.fsPath);
    assert.equal(configuration.cwd,"C:\\学习");
    const executable=()=>factory.createDebugAdapterDescriptor({configuration}).command;
    assert.equal(executable(),"C:\\Velo tools\\velo-dap.exe");
    adapter="D:\\another\\velo-dap.exe";
    assert.equal(executable(),adapter);
    adapter=".\\untrusted.exe";
    assert.throws(executable);
    host.workspace.isTrusted=false;
    assert.throws(executable);
});

test("F5 keeps configured launches and the toolbar starts the saved file directly", async () => {
    const commands = {}, started = [], launches = [], builtin = [];
    const uri = { scheme: "file", fsPath: "/tmp/Velo Project/current.vl" };
    const host = {
        Uri: class {},
        workspace: { isTrusted: true, getWorkspaceFolder: () => undefined,
            getConfiguration: () => ({ get: () => launches }) },
        commands: {
            registerCommand(id, fn) { commands[id] = fn; },
            executeCommand(id) { builtin.push(id); }
        },
        debug: {
            registerDebugConfigurationProvider() {},
            registerDebugAdapterDescriptorFactory() {},
            startDebugging(folder, config) { started.push(config); return true; }
        },
        window: {
            activeTextEditor: { document: { languageId: "velo", uri } },
            showWarningMessage() {}, showInformationMessage() {}
        }
    };
    const api = {};
    vm.runInNewContext(fs.readFileSync(require.resolve("../out/debug.js"), "utf8"), {
        exports: api, process, require: name => name === "vscode" ? host : name === "node:path" ? path.posix : require(name)
    });
    let saved = false;
    api.registerDebugTools({subscriptions:[]}, {}, () => "velo", async () => saved ? uri : undefined);
    const f5 = () => commands["velo.debugFile"]({ useLaunchConfig: true });
    assert.equal(await f5(), false);
    assert.equal(started.length, 0);
    saved = true;
    assert.equal(await f5(), true);
    assert.equal(started[0].program, uri.fsPath);
    assert.equal(started[0].cwd, "/tmp/Velo Project");
    launches.push({ type: "velo", args: ["custom"] });
    await f5();
    assert.deepEqual(builtin, ["workbench.action.debug.start"]);
    assert.equal(await commands["velo.debugFile"](), true);
    assert.equal(started.length, 2);
    host.workspace.isTrusted = false;
    assert.equal(await f5(), false);
    assert.equal(started.length, 2);
});
