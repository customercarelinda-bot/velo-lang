const assert = require("node:assert/strict");
const { test } = require("node:test");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const vm = require("node:vm");
const { functionAt, selectAssembly } = require("../out/assembly.js");

test("both context actions require trust and preview only targets .vl files", () => {
    const { contributes } = require("../package.json");
    for (const id of ["velo.previewAssembly", "velo.compareBenchmarks"]) {
        const command = contributes.commands.find(item => item.command === id);
        assert.equal(command.enablement, "isWorkspaceTrusted");
        const when = contributes.menus["editor/context"].find(item => item.command === id).when;
        assert.match(when, /editorLangId == velo/);
        assert.equal(when.includes("resourceExtname == .vl"), id === "velo.previewAssembly");
    }
});

test("logical lines track decorators, methods, nested functions, comments and multiline literals", () => {
    const code = [
        "struct A:", "    @inline(always)", "    pub fn compute[T](", "        self, x: T",
        "    ) -> T:", "        # fn ignored():", "        fn nested():", '            print("([#")',
        '        message = """', "fn ignored():", '"""', "        return x", "const END = 0"
    ].join("\r\n");
    for (const line of [1, 2, 3, 4, 5, 8, 9, 10, 11]) {
        assert.deepEqual(functionAt(code, line), { name: "compute", line: 3, indent: 4 });
    }
    assert.equal(functionAt(code, 7).name, "nested");
    assert.equal(functionAt(code, 12), undefined);
    assert.equal(functionAt("async fn run():\n    await work()", 1).name, "run");
    assert.equal(functionAt("comptime fn calc():\n    return 1", 1).name, "calc");
});

const section = (file, line, name) =>
    "# Velo function " + name + "\n# source " + file + ":" + line + ":1\nVCode\n" +
    "# x86-64 disassembly (Intel, before relocation)\n+00000000  ff  ret\n";

test("function selection uses the file and line, preserves specializations and hides unrelated assembly", () => {
    const file = path.resolve("工程 & source.vl");
    const listing = [
        section(file, 3, "A.call"), section("sibling.vl", 7, "B.call"),
        section(file, 7, "B.call[Int]"), section(file, 7, "B.call[Float]"),
        section(file, 7, "B.call$lambda0"), "# Velo function velo_main\nret\n"
    ].join("\n").replace(/\n/g, "\r\n");
    const content = selectAssembly(listing, file, 7, process.cwd());
    assert.match(content, /^# Velo function B\.call\[Int\]/);
    assert.match(content, /B\.call\[Float\]/);
    assert.equal(content.match(/disassembly/g).length, 2);
    assert.doesNotMatch(content, /sibling|A\.call|lambda|velo_main|VCode/);
    assert.equal(selectAssembly(listing, file, 8, process.cwd()), "");
});

test("non-x86 backend assembly is still available", () => {
    const file = path.resolve("a.vl");
    const listing = "# Velo function main\n# source a.vl:1:1\n  add x0, x0, x1";
    assert.equal(selectAssembly(listing, file, 1, process.cwd()), listing);
});

function fixture(t) {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "velo & 预览-"));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const file = path.join(root, "src", "a & $b.vl");
    fs.mkdirSync(path.dirname(file));
    fs.writeFileSync(file, "fn main():\n    print(42)\n");
    const uri = fsPath => ({ fsPath, scheme: "file", toString: () => "file:" + fsPath });
    const doc = { languageId: "velo", uri: uri(file), version: 1, getText: () => fs.readFileSync(file, "utf8") };
    const editor = { document: doc, selection: { active: { line: 1 } } };
    const commands = {}, calls = [], messages = [], settings = {}, options = {};
    const show = message => messages.push(message);
    const host = {
        Uri: { file: uri, from: value => ({ ...value, toString: () => JSON.stringify(value) }) },
        commands: { registerCommand: (id, fn) => { commands[id] = fn; } },
        workspace: {
            isTrusted: true, workspaceFolders: [{ uri: uri(root) }],
            getConfiguration: () => ({ get: key => settings[key] }),
            getWorkspaceFolder: () => host.workspace.workspaceFolders?.[0],
            registerTextDocumentContentProvider: (_, provider) => { host.provider = provider; },
            onDidCloseTextDocument: fn => { host.close = fn; },
            openTextDocument: async uri => ({ uri, text: host.provider.provideTextDocumentContent(uri) })
        },
        window: {
            activeTextEditor: editor, visibleTextEditors: [editor],
            showErrorMessage: show, showWarningMessage: show, showInformationMessage: show,
            showTextDocument: async doc => { host.shown = doc; },
            withProgress: (_, callback) => callback()
        },
        ProgressLocation: { Notification: 1 }, ViewColumn: { Beside: -2 },
        TaskScope: { Workspace: 2 }, TaskRevealKind: { Always: 1 }, TaskPanelKind: { Dedicated: 2 },
        ProcessExecution: class {
            constructor(process, args, options) { Object.assign(this, { process, args, options }); }
        },
        Task: class {
            constructor(definition, scope, name, source, execution) {
                Object.assign(this, { definition, scope, name, source, execution });
            }
        },
        tasks: {
            executeTask: async task => { calls.push(task); return { task }; },
            onDidEndTaskProcess: fn => { host.finish = fn; }
        }
    };
    const execFile = (cli, args, config, done) => {
        const directory = path.dirname(args[args.indexOf("-o") + 1]);
        calls.push({ cli, args, config, directory });
        if (options.stale) doc.version++;
        if (options.error) return done(new Error("src/a.vl:2:1 compile error"));
        fs.writeFileSync(path.join(directory, "preview.s"), section(file, 1, "main") + section(file, 4, "other"));
        done(null, "");
    };
    const modules = { vscode: host, "node:child_process": { execFile }, "./assembly": require("../out/assembly.js"),
        "./docsPreview": require("../out/docsPreview.js") };
    const api = {}, cli = path.join(root, "Velo Tools", "velo");
    vm.runInNewContext(fs.readFileSync(require.resolve("../out/commands.js"), "utf8"), {
        process, exports: api, require: name => modules[name] ?? require(name)
    });
    api.registerCompilerCommands({ subscriptions: [] }, { appendLine: show, show() {} },
        () => cli, async () => options.cancel ? undefined : doc.uri);
    return { preview: commands["velo.previewAssembly"], bench: commands["velo.compareBenchmarks"],
        docs: commands["velo.doc"], wasm: commands["velo.buildWasm"],
        host, doc, file, root, cli, options, calls, settings, messages };
}

test("doc and Wasm honor trust, file types and canceled saves", async t => {
    const f = fixture(t);
    f.host.workspace.isTrusted = false;
    await f.docs();
    await f.wasm();
    f.host.workspace.isTrusted = true;
    f.options.cancel = true;
    await f.docs();
    await f.wasm();
    f.options.cancel = false;
    f.doc.uri.fsPath += "h";
    await f.wasm();
    assert.equal(f.calls.length, 0);
    assert.ok(!fs.existsSync(path.join(path.dirname(f.file), "target")));
});

test("offline docs preserve search and allow navigation only within the generated site", () => {
    const { docLink, previewHtml } = require("../out/docsPreview.js");
    assert.deepEqual(docLink("module-std.math.html#fn-pow_mod"), { page:"module-std.math.html", anchor:"fn-pow_mod" });
    assert.deepEqual(docLink("index.html"), { page:"index.html", anchor:"" });
    for (const bad of [null, {}, "https://invalid", "file:///foo", "../index.html", "module-../a.html",
        "module-x.html#</script>", "index.html?query", "module-hi%2f.html", "index.html#x\n"]) {
        assert.equal(docLink(bad), undefined);
    }
    const html = previewHtml('<head><script defer src="search_index.js"></script><link href="style.css"></head>' +
        '<body><img src="velo.svg"><a href="module-x.html">x</a></body>', "resource:", file => "resource:" + file, "fn-x");
    assert.match(html, /Content-Security-Policy/);
    assert.match(html, /script-src 'nonce-/);
    assert.match(html, /src="resource:search_index.js" nonce="/);
    assert.match(html, /href="resource:style.css"/);
    assert.match(html, /src="resource:velo.svg"/);
    assert.match(html, /href="module-x.html"/);
    assert.match(html, /getElementById\("fn-x"\)/);
});

test("builds without a shell, renders only the selected assembly and cleans both copies", async t => {
    const f = fixture(t);
    const result = await f.preview(f.doc.uri);
    assert.equal(result?.scheme, "velo-assembly", f.messages.join("\n"));
    assert.match(f.host.shown.text, /^# Velo function main/);
    assert.doesNotMatch(f.host.shown.text, /other/);
    const call = f.calls[0];
    assert.equal(call.cli, f.cli);
    assert.deepEqual([...call.args.slice(0, 6)], ["build", f.file, "-O3", "-C", "target-cpu=native", "--emit-asm"]);
    assert.equal(call.config.shell, undefined);
    assert.ok(!fs.existsSync(call.directory));
    f.host.close(f.host.shown);
    assert.equal(f.host.provider.provideTextDocumentContent(result), undefined);
});

test("uses project entry for a sibling implementation and reports CLI errors without leaking artifacts", async t => {
    const f = fixture(t);
    fs.writeFileSync(path.join(f.root, "velo.toml"), "");
    fs.writeFileSync(f.file, "fn add():\n    return 1\n");
    f.options.error = true;
    await f.preview();
    assert.equal(f.calls[0].args[1], f.root);
    assert.equal(f.calls[0].config.cwd, f.root);
    assert.ok(!fs.existsSync(f.calls[0].directory));
    assert.match(f.messages.join("\n"), /src\/a.vl:2:1 compile error/);
    assert.equal(f.host.shown, undefined);
});

test("trust, headers, cancellation, missing function and edits during build prevent stale previews", async t => {
    const f = fixture(t);
    f.host.workspace.isTrusted = false;
    await f.preview();
    await f.bench();
    f.host.workspace.isTrusted = true;
    f.doc.uri.fsPath += "h";
    await f.preview();
    f.doc.uri.fsPath = f.file;
    f.options.cancel = true;
    await f.preview();
    f.options.cancel = false;
    fs.writeFileSync(f.file, "const A = 2\n");
    await f.preview();
    assert.equal(f.calls.length, 0);
    fs.writeFileSync(f.file, "fn main():\n    print(2)\n");
    f.options.stale = true;
    await f.preview();
    assert.equal(f.calls.length, 1);
    assert.equal(f.host.shown, undefined);
});

test("bench resolves the repository suite, executes process arguments and accepts an explicit quick suite", async t => {
    const f = fixture(t);
    const root = path.join(f.root, "benchmarks");
    fs.mkdirSync(path.join(root, "suite"), { recursive: true });
    fs.writeFileSync(path.join(root, "suite", "outputs.md5"), "");
    const { task } = await f.bench(f.doc.uri);
    assert.equal(task.definition.operation, "bench");
    assert.equal(task.execution.process, f.cli);
    assert.deepEqual([...task.execution.args], ["bench", "--compare-cpp", "--root", root]);
    assert.equal(task.execution.options.cwd, f.root);
    f.settings.benchmarkRoot = "missing";
    assert.equal(await f.bench(), undefined);
    assert.match(f.messages.at(-1), /velo.benchmarkRoot/);
    f.settings.benchmarkRoot = "benchmarks";
    f.settings.benchmarkQuick = true;
    const quick = await f.bench();
    assert.deepEqual([...quick.task.execution.args], ["bench", "--compare-cpp", "--root", root, "--quick"]);
    assert.equal(f.calls.length, 2);
    f.host.finish({ execution: quick, exitCode: 1 });
    assert.match(f.messages.at(-1), /退出码 1/);
});
