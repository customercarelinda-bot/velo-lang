// Run inside an isolated VS Code Extension Development Host using --extensionTestsPath.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const vscode = require("vscode");

async function checkInteractiveRun() {
    const folder = process.env.VELO_TEST_FOLDER;
    assert.equal(vscode.workspace.workspaceFolders?.length ?? 0, folder ? 1 : 0);
    const parent = folder || (process.env.VELO_TEST_REPORT ? path.dirname(process.env.VELO_TEST_REPORT) : os.tmpdir());
    const dir = fs.mkdtempSync(path.join(parent, "Velo 单文件 & "));
    const file = path.join(dir, "输入 & 输出.vl");
    const result = path.join(dir, "sum.txt");
    const previous = new Set(vscode.window.terminals);
    let terminal, ended, timeout;
    const isRun = execution => execution.task.definition.type === "velo";
    const listener = vscode.tasks.onDidEndTaskProcess(event => {
        if (isRun(event.execution)) ended = event;
    });
    try {
        // A relative output file verifies the working directory and tells the
        // test exactly when the program is ready for interactive input.
        fs.writeFileSync(file, 'fn main():\n    print("stale")\n');
        const doc = await vscode.workspace.openTextDocument(file);
        const editor = await vscode.window.showTextDocument(doc);
        const source = `from std.fs import is_file, write_text
from std.io import FastScanner
from std.test import assert

fn main():
    assert(is_file("输入 & 输出.vl"))
    print("Two integers:")
    write_text("sum.txt", "ready")
    let input = FastScanner.stdin()
    let a = input.next_int()
    let b = input.next_int()
    let total = a + b
    print(total)
    write_text("sum.txt", f"{total}")
`;
        const range = new vscode.Range(doc.positionAt(0), doc.positionAt(doc.getText().length));
        assert.ok(await editor.edit(edit => edit.replace(range, source)));
        assert.ok(doc.isDirty);
        await Promise.race([
            vscode.commands.executeCommand("velo.runFile", doc.uri),
            new Promise((_, reject) => {
                timeout = setTimeout(() => reject(new Error("Run command timed out")), 10000);
            })
        ]);
        clearTimeout(timeout);
        assert.ok(!doc.isDirty, "Run should save the current document");
        for (let i = 0; i < 200 && !ended; i++) {
            const active = vscode.window.activeTerminal;
            if (!terminal && active && !previous.has(active) && fs.existsSync(result)) {
                terminal = active;
                terminal.sendText("17 25", true);
            }
            await new Promise(resolve => setTimeout(resolve, 75));
        }
        assert.ok(ended, terminal ? "Run did not finish after stdin" : "Run did not reach input in a focused terminal");
        assert.equal(ended.exitCode, 0, JSON.stringify({
            code: ended.exitCode, sentInput: !!terminal,
            program: ended.execution.task.execution?.process,
            terminals: vscode.window.terminals.map(t => [t.name, t.exitStatus]),
            result: fs.existsSync(result) && fs.readFileSync(result, "utf8")
        }));
        assert.ok(terminal, "Run exited before reading stdin");
        assert.equal(fs.readFileSync(result, "utf8"), "42");
    } finally {
        clearTimeout(timeout);
        listener.dispose();
        if (!ended) vscode.tasks.taskExecutions.find(isRun)?.terminate();
        terminal?.dispose();
        if (vscode.window.activeTextEditor?.document.uri.fsPath === file) {
            await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
        }
        fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
    }
}

async function checkStage18(root, invoke) {
    const project = path.join(root, "examples", "stage18");
    const open = file => vscode.workspace.openTextDocument(path.join(project, file));
    const at = (doc, needle) => {
        const offset = doc.getText().indexOf(needle);
        assert.ok(offset >= 0, needle);
        return doc.positionAt(offset + 1);
    };
    const main = await open("src/main.vl");
    await vscode.window.showTextDocument(main);
    const text = main.getText();
    const hints = await invoke("InlayHintProvider", main.uri,
        new vscode.Range(main.positionAt(0), main.positionAt(text.length)));
    const labels = hints.map(h => h.label);
    for (const expected of [": Point", ": Batch[Int, 3]", " = 3", " = 9"]) {
        assert.ok(labels.includes(expected), JSON.stringify(labels));
    }
    assert.equal(main.getText(), text);
    assert.ok(!main.isDirty);
    const hover = await invoke("HoverProvider", main.uri, at(main, "point ="));
    const markdown = hover.flatMap(h => h.contents).map(c => typeof c === "string" ? c : c.value).join("\n");
    assert.match(markdown, /sizeof\(Point\) = 16/);
    assert.match(markdown, /alignof\(Point\) = 8/);
    const paths = await invoke("CompletionItemProvider", main.uri, at(main, "geometry.vlh"));
    assert.ok(paths.items.some(item => (item.label.label || item.label) === "geometry.vlh"));
    const header = await open("include/geometry.vlh");
    assert.equal(header.languageId, "velo");
    const impl = await invoke("ImplementationProvider", header.uri, at(header, "norm_squared"));
    const body = await open("src/geometry.vl");
    const target = entries => (entries[0].targetUri ?? entries[0].uri).fsPath;
    assert.equal(target(impl), body.uri.fsPath);
    const decl = await invoke("DeclarationProvider", body.uri, at(body, "norm_squared"));
    assert.equal(target(decl), header.uri.fsPath);

    const hot = await vscode.workspace.openTextDocument(path.join(root, "examples/stage17/hot_loop.vl"));
    const editor = await vscode.window.showTextDocument(hot);
    const pos = at(hot, "total = total");
    editor.selection = new vscode.Selection(pos, pos);
    const uri = await vscode.commands.executeCommand("velo.previewAssembly", hot.uri);
    assert.equal(uri?.scheme, "velo-assembly", "No native listing for sum_squares");
    const listing = await vscode.workspace.openTextDocument(uri);
    assert.match(listing.getText(), /^# Velo function .*sum_squares/);
    assert.doesNotMatch(listing.getText(), /^# Velo function .*main/m);
    if (process.arch === "x64") assert.match(listing.getText(), /\bimul\b/i);
    await vscode.commands.executeCommand("workbench.action.closeActiveEditor");
    if (!process.env.VELO_TEST_BENCH) return;
    const config = vscode.workspace.getConfiguration("velo", hot.uri);
    const full = process.env.VELO_TEST_BENCH === "full";
    assert.equal(config.get("benchmarkQuick"), !full);
    const bench = config.get("benchmarkRoot");
    const report = full ? path.join(bench, "V5_BENCHMARK_REPORT.md")
        : path.join(path.dirname(bench), "target/velo-bench/quick/report.md");
    const previous = fs.existsSync(report) ? fs.statSync(report).mtimeMs : -1;
    let task, ended;
    const listener = vscode.tasks.onDidEndTaskProcess(event => {
        if (event.execution.task.definition.operation === "bench") ended = event;
    });
    try {
        task = await vscode.commands.executeCommand("velo.compareBenchmarks", hot.uri);
        assert.ok(task, "Benchmark task did not start");
        const deadline = Date.now() + (full ? 1800000 : 150000);
        while (!ended && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 200));
        assert.ok(ended, "Benchmark task timed out");
        assert.equal(ended.exitCode, 0, "Benchmark comparison failed");
        assert.ok(fs.statSync(report).mtimeMs > previous, "Benchmark report was not refreshed");
        const summary = fs.readFileSync(report, "utf8");
        assert.ok(summary.includes(full ? "完整规模" : "缩小规模验证"));
        for (const name of ["hld", "matrix", "sort", "sieve", "json", "ray"]) {
            assert.ok(summary.includes("| " + name + " |"), name + " missing from comparison");
        }
    } finally {
        listener.dispose();
        if (!ended) task?.terminate();
    }
}

async function checkNativeDebugger(root) {
    // Exercise VS Code's actual adapter resolution and breakpoint plumbing.
    const doc = await vscode.workspace.openTextDocument(path.join(root, "examples/stage23/debug.vl"));
    await vscode.window.showTextDocument(doc);
    const location = new vscode.Location(doc.uri, doc.positionAt(doc.getText().indexOf("let result = add_at")));
    const point = new vscode.SourceBreakpoint(location, true, "i == 1 and values.len() == 3");
    const packets = [];
    let session, ended;
    const tracker = vscode.debug.registerDebugAdapterTrackerFactory("velo", {
        createDebugAdapterTracker(active) {
            session = active;
            return { onDidSendMessage(message) {
                if (message.type !== "event") return;
                if (message.event === "terminated" || message.event === "exited") ended = true;
                packets.push(message);
            } };
        }
    });
    async function event(name) {
        for (let i = 0; i < 300; i++) {
            const index = packets.findIndex(p => p.event === name);
            if (index >= 0) return packets.splice(index, 1)[0].body;
            if (packets.some(p => p.event === "terminated")) break;
            await new Promise(resolve => setTimeout(resolve, 50));
        }
        assert.fail("Missing " + name + " in " + JSON.stringify(packets));
    }
    try {
        vscode.debug.addBreakpoints([point]);
        const extension = vscode.extensions.getExtension("velo-lang.velo-language");
        const binding = extension.packageJSON.contributes.keybindings.find(b => b.key === "f5");
        assert.equal(binding.command, "velo.debugFile");
        assert.ok(await vscode.commands.executeCommand(binding.command, binding.args));
        const stop = await event("stopped");
        assert.equal(stop.reason, "breakpoint");
        const thread = { threadId: stop.threadId };
        const trace = await session.customRequest("stackTrace", thread);
        const frame = trace.stackFrames[0];
        assert.equal(frame.line, 19);
        const result = await session.customRequest("evaluate", {
            frameId: frame.id, expression: "total + values[1] + pos.x", context: "watch"
        });
        assert.equal(result.result, "58");
        await session.customRequest("stepIn", thread);
        await event("stopped");
        const inner = await session.customRequest("stackTrace", thread);
        assert.equal(inner.stackFrames[0].name, "add_at");
        await session.customRequest("continue", thread);
        assert.equal((await event("exited")).exitCode, 0);
        await event("terminated");
    } finally {
        vscode.debug.removeBreakpoints([point]);
        if (!ended && session && vscode.debug.activeDebugSession === session) await vscode.debug.stopDebugging(session);
        tracker.dispose();
    }
}

async function checkStage26() {
    const root = process.env.VELO_TEST_FOLDER || path.dirname(process.env.VELO_TEST_REPORT);
    const dir = fs.mkdtempSync(path.join(root, "阶段 26 & "));
    const file = path.join(dir, "hello.vl");
    fs.writeFileSync(file, '### Multiply by two\npub fn twice(x: i64) -> i64:\n    return x * 2\n\nfn main():\n    print(twice(21))\n');
    const doc = await vscode.workspace.openTextDocument(file);
    await vscode.window.showTextDocument(doc);
    const wasm = await vscode.commands.executeCommand("velo.buildWasm");
    assert.ok(wasm?.fsPath, "Missing Wasm artifact");
    const binary = fs.readFileSync(wasm.fsPath);
    assert.ok(WebAssembly.validate(binary));
    let stdout = "";
    const { instance } = await WebAssembly.instantiate(binary, { wasi_snapshot_preview1: {
        fd_write(fd, base, count, written) {
            assert.equal(fd, 1);
            const bytes = Buffer.from(instance.exports.memory.buffer);
            let total = 0;
            for (let i = 0; i < count; i++) {
                const at = bytes.readUInt32LE(base + 8 * i);
                const len = bytes.readUInt32LE(base + 8 * i + 4);
                stdout += bytes.toString("utf8", at, at + len);
                total += len;
            }
            bytes.writeUInt32LE(total, written);
            return 0;
        }
    } });
    instance.exports._start();
    assert.equal(stdout.trim(), "42");
    assert.ok(fs.existsSync(wasm.fsPath.replace(/\.wasm$/, ".html")));
    assert.ok(fs.existsSync(wasm.fsPath.replace(/\.wasm$/, ".js")));
    const report = await vscode.commands.executeCommand("velo.doc");
    assert.ok(report?.fsPath, "Missing API docs");
    const index = JSON.parse(fs.readFileSync(path.join(path.dirname(report.fsPath), "search_index.json")));
    assert.ok(index.some(item => item.name === "twice" && item.docs.includes("Multiply by two")));
    const hasView = type => vscode.window.tabGroups.all.some(group => group.tabs.some(t =>
        t.input instanceof vscode.TabInputWebview && t.input.viewType.endsWith(type)));
    async function waitForView(type) {
        for (let i = 0; i < 60 && !hasView(type); ++i) await new Promise(resolve => setTimeout(resolve, 50));
        assert.ok(hasView(type), "Missing " + type + " panel");
    }
    await waitForView("velo.doc");
    await vscode.window.showTextDocument(doc, vscode.ViewColumn.One);
    assert.equal(await vscode.commands.executeCommand("velo.profile", "instrument"), true);
    await waitForView("velo.profile");
}

async function check() {
    const invoke = (cmd, ...args) => vscode.commands.executeCommand("vscode.execute" + cmd, ...args);
    // Activate via the command before opening any .vl files or folders.
    await vscode.commands.executeCommand("velo.newFile");
    const untitled = vscode.window.activeTextEditor?.document;
    assert.ok(untitled?.isUntitled);
    try {
        assert.equal(untitled.languageId, "velo");
        assert.equal(untitled.getText().replace(/\r\n/g, "\n"), 'fn main():\n    print("Hello, Velo!")\n');
        assert.ok(vscode.extensions.getExtension("velo-lang.velo-language")?.isActive);
        assert.ok(vscode.workspace.isTrusted);
        const entries = await invoke("DocumentSymbolProvider", untitled.uri);
        assert.ok(entries.some(entry => entry.name === "main"));
    } finally {
        if (vscode.window.activeTextEditor?.document === untitled) {
            await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
        }
    }
    await checkInteractiveRun();
    await checkStage26();
    const root = path.resolve(__dirname, "../../..");
    await checkNativeDebugger(root);
    await checkStage18(root, invoke);
    const file = path.join(root, "examples", "editor.vl");
    const doc = await vscode.workspace.openTextDocument(file);
    assert.equal(doc.languageId, "velo");
    const at = new vscode.Position(14, 24);
    const hover = await invoke("HoverProvider", doc.uri, at);
    const markdown = hover.flatMap(h => h.contents).map(c => typeof c === "string" ? c : c.value);
    assert.match(markdown.join("\n"), /greatest common divisor/);
    const definitions = await invoke("DefinitionProvider", doc.uri, at);
    assert.equal((definitions[0].range || definitions[0].targetRange).start.line, 9);
    const symbols = await invoke("DocumentSymbolProvider", doc.uri);
    assert.ok(symbols.some(s => s.name === "Pair"));
    const items = await invoke("CompletionItemProvider", doc.uri, new vscode.Position(14, 22), ".");
    for (const word of ["left", "right", "divisor"]) {
        assert.ok(items.items.some(item => (item.label.label || item.label) === word), word);
    }
    const scratch = await vscode.workspace.openTextDocument({
        language: "velo", content: "fn main( ):\n    print(1+2)\n"
    });
    const changes = await invoke("FormatDocumentProvider", scratch.uri, { tabSize: 4, insertSpaces: true });
    // The extension host may minimize a full replacement into multiple edits.
    let formatted = scratch.getText();
    for (const edit of changes.sort((a, b) => b.range.start.compareTo(a.range.start))) {
        const begin = scratch.offsetAt(edit.range.start);
        const end = scratch.offsetAt(edit.range.end);
        formatted = formatted.slice(0, begin) + edit.newText + formatted.slice(end);
    }
    assert.equal(formatted.replace(/\r\n/g, "\n"), "fn main():\n    print(1 + 2)\n");
    const invalid = await vscode.workspace.openTextDocument({
        language: "velo", content: 'fn main():\n    let n: Int = "text"\n'
    });
    for (let i = 0; i < 60; i++) {
        const reports = vscode.languages.getDiagnostics(invalid.uri);
        if (reports.some(d => d.source === "velo" && d.severity === vscode.DiagnosticSeverity.Error)) {
            return "Passed activation, single-file save and run, terminal stdin (17 + 25 = 42), WASI execution (42) and web glue, API docs panel, flamegraph panel, F5 command, native conditional breakpoint, watch, step-in and continue, .vlh navigation, path completion, inlay hints, layout, assembly preview, hover, definition, symbols, completion, formatting and diagnostics"
                + (process.env.VELO_TEST_BENCH ? ", six benchmark comparisons" : "");
        }
        await new Promise(resolve => setTimeout(resolve, 100));
    }
    assert.fail("Expected a type diagnostic");
}

exports.run = async function () {
    const report = process.env.VELO_TEST_REPORT;
    try {
        const message = await check();
        if (report) fs.writeFileSync(report, message);
        console.log(message);
    } catch (error) {
        if (report) fs.writeFileSync(report, error.stack);
        throw error;
    }
};
