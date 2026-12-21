const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { before, test } = require("node:test");
const onig = require("vscode-oniguruma");
const tm = require("vscode-textmate");
const manifest = require("../package.json");

let grammar;
before(async () => {
    const wasm = fs.readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm"));
    await onig.loadWASM(wasm);
    const entry = manifest.contributes.grammars[0];
    const file = path.resolve(__dirname, "..", entry.path);
    const registry = new tm.Registry({
        onigLib: Promise.resolve({
            createOnigScanner: patterns => new onig.OnigScanner(patterns),
            createOnigString: text => new onig.OnigString(text)
        }),
        loadGrammar: async scope => scope === entry.scopeName
            ? tm.parseRawGrammar(fs.readFileSync(file, "utf8"), file)
            : null
    });
    grammar = await registry.loadGrammar(entry.scopeName);
});

function tokenize(source) {
    let state = tm.INITIAL;
    return source.split("\n").flatMap(line => {
        const result = grammar.tokenizeLine(line, state);
        state = result.ruleStack;
        return result.tokens.map(token => ({
            text: line.slice(token.startIndex, token.endIndex),
            scopes: token.scopes
        }));
    });
}

function has(tokens, text, scope) {
    assert.ok(tokens.some(t => t.text === text && t.scopes.some(s => s.startsWith(scope))),
        JSON.stringify({ text, scope, tokens }));
}

test("every reserved keyword in velo-lexer is highlighted", () => {
    const rust = fs.readFileSync(path.join(__dirname, "../../../crates/velo-lexer/src/lib.rs"), "utf8");
    const table = rust.match(/pub const KEYWORDS:[^=]*=\s*&\[([^\]]+)\]/)[1];
    const words = [...table.matchAll(/"(\w+)"/g)].map(m => m[1]);
    assert.equal(words.length, 46);
    for (const word of words) {
        const tokens = tokenize(word);
        assert.equal(tokens.length, 1, word);
        assert.notEqual(tokens[0].scopes.at(-1), "source.velo", word);
    }
    has(tokenize("let letdown = 1"), "letdown", "variable");
});

test("contextual spellings, doc comments, type names and decorators", () => {
    const src = [
        "### Compute a score", "@test", "async fn check(mut data: Vec[i64]) where T: Eq:",
        "    case Some(item):", "    catch error:", "import std.math as math", "# done"
    ].join("\n");
    const tokens = tokenize(src);
    for (const name of ["case", "catch", "as", "where"]) {
        has(tokens, name, "keyword");
    }
    has(tokens, "async", "storage.modifier");
    has(tokens, "mut", "storage.modifier");
    has(tokens, "check", "entity.name.function");
    has(tokens, "test", "entity.name.function.decorator");
    has(tokens, "Vec", "support.type");
    has(tokens, "i64", "support.type");
    has(tokens, "### Compute a score", "comment.line.documentation");
    has(tokens, "# done", "comment.line");
    for (const name of ["async", "case", "where", "as", "catch", "mut"]) {
        has(tokenize("let " + name + " = 42"), name, "variable.other");
    }
});

test("headers, conditional compilation and hygienic macro calls", () => {
    const tokens = tokenize('include <geo/point.vlh>\ninclude "constants.vlh"\n@cfg(feature = "simd")\ncomptime fn id[T](x: T) -> T:\n    return x\nmacro twice(x) = x + x\nprint(twice!(4))');
    has(tokens, "include", "keyword.control.import");
    has(tokens, "<geo/point.vlh>", "string.unquoted.header");
    has(tokens, '"constants.vlh"', "string.quoted.double.header");
    has(tokens, "cfg", "entity.name.function.decorator.compiler");
    has(tokens, "comptime", "storage.modifier");
    has(tokens, "macro", "storage.type");
    has(tokens, "twice", "entity.name.function.macro");
    has(tokens, "!", "punctuation.definition.macro");
    for (const name of ["include", "macro", "comptime"]) {
        has(tokenize("let " + name + " = 1"), name, "variable.other");
    }
});

test("operator methods, comptime blocks and nested list comprehensions", () => {
    const tokens = tokenize([
        "@inline(always)", "fn __index_set__(mut self, i: usize, x: Int):",
        "    let a = comptime:", "        return 42",
        "    let nested = [[v for v in x if v] for x in xs]",
        "    self.__add__[Int](a)"
    ].join("\n"));
    has(tokens, "inline", "entity.name.function.decorator.compiler");
    has(tokens, "comptime", "storage.modifier.comptime");
    has(tokens, "usize", "support.type");
    for (const name of ["__index_set__", "__add__"]) has(tokens, name, "entity.name.function.operator");
    for (const kw of ["for", "in", "if"]) has(tokens, kw, "keyword.control.comprehension");
    assert.equal(tokens.filter(t => t.text === "for" && t.scopes.includes("keyword.control.comprehension.velo")).length, 2);
    has(tokenize("for x in xs:"), "for", "keyword.control.velo");
});

test("half-open and inclusive ranges are individual operators", () => {
    const tokens = tokenize("[x for x in 0..n]\n[[] for _ in 0..=n]");
    has(tokens, "..", "keyword.operator");
    has(tokens, "..=", "keyword.operator");
});

test("numeric separators, bases, exponent, nested interpolation and escapes", () => {
    for (const value of ["0xFF_FF", "0b10_10", "0o7_1", "12_345", "1_0.25e-3", "7E+3"]) {
        has(tokenize(value), value, "constant.numeric");
    }
    const tokens = tokenize('f"{{a}} {f"{double(2)}"} {3 + 4}" # after');
    has(tokens, "{{", "constant.character.escape.brace");
    has(tokens, "double", "entity.name.function");
    has(tokens, "+", "keyword.operator");
    has(tokens, "4", "meta.embedded.expression");
    has(tokens, "# after", "comment.line");
    has(tokenize("'\\u{1F4A1}'"), "\\u{1F4A1}", "constant.character.escape");
});

test("raw and multiline strings protect literal comment markers", () => {
    const tokens = tokenize('r"\\n # hello"\n"""first\n# not a comment\nlast""" # real');
    has(tokens, "\\n # hello", "string.quoted.double.raw");
    has(tokens, "# not a comment", "string.quoted.triple");
    has(tokens, "# real", "comment.line");
});

test("Velo v3 ownership, regions, GPU and C ABI annotations are contextual", () => {
    const tokens = tokenize('@noarc\nfn run():\n    region pool:\n        pool.alloc(3)\n' +
        '@kernel(workgroup = [16, 16, 1])\nfn gpu_add(x: vec3):\n    pass\n' +
        '@repr(C)\nstruct Point:\n    x: i32\nextern "C" fn size() -> i64');
    for (const name of ["noarc", "kernel", "repr"]) {
        has(tokens, name, "entity.name.function.decorator.compiler");
    }
    has(tokens, "region", "keyword.control.region");
    has(tokens, "pool", "variable.other.region");
    has(tokens, "vec3", "support.type");
    has(tokens, "extern", "storage.modifier.extern");
    has(tokens, '"C"', "string.quoted.double.abi");
    has(tokens, "C", "constant.language.abi");
    has(tokens, "size", "entity.name.function");
    has(tokenize("let region = 3"), "region", "variable.other");
    has(tokenize("let extern = 1"), "extern", "variable.other");
    has(tokenize('"@noarc region p:"'), "@noarc region p:", "string.quoted");
});

test("Velo 5 annotations, optional operators and prelude calls", () => {
    const tokens = tokenize("@derive(Debug, Clone, Eq, Json, Save)\n@soa\nlet n = next?.score ?? input_int()\nprintln(n)");
    for (const name of ["derive", "soa"]) has(tokens, name, "entity.name.function.decorator.compiler");
    for (const op of ["?.", "??"]) has(tokens, op, "keyword.operator");
    for (const fn of ["input_int", "println"]) has(tokens, fn, "support.function");
    has(tokenize("obj.map()"), "map", "entity.name.function");
    has(tokenize('"v?.x ?? 1"'), "v?.x ?? 1", "string.quoted");
});

test("every shipped module has a complete dotted name in imports", () => {
    const std = path.resolve(__dirname, "../../../stdlib");
    for (const module of fs.readdirSync(std, { recursive: true })) {
        if (!module.endsWith(".vl")) continue;
        const dotted = module.replace(/\.vl$/, "").split(path.sep).filter(s => s !== "mod");
        const scope = dotted[0] === "game" ? "support.module.veloplay" : "support.module.std";
        const tokens = tokenize("import std." + dotted.join("."));
        for (const name of dotted) has(tokens, name, scope);
    }
    assert.ok(!tokenize("std.imgur").some(t => t.scopes.some(scope => scope.startsWith("support.module"))));
});

test("VeloPlay recognizes the complete game API type, color and preset lists", () => {
    const game = path.join(__dirname, "../../../stdlib/game");
    const source = fs.readdirSync(game).filter(f => f.endsWith(".vl"))
        .map(f => fs.readFileSync(path.join(game, f), "utf8")).join("\n");
    for (const [pattern, prefix, scope] of [
        [/^pub (?:struct|class|type|enum) (\w+)/gm, "", "support.type.veloplay"],
        [/^pub const Color_(\w+)/gm, "Color.", "support.constant.color.veloplay"],
        [/^pub fn sfx_(\w+)/gm, "sfx.", "support.function.veloplay"]
    ]) {
        const names = Array.from(source.matchAll(pattern), m => m[1]);
        assert.ok(names.length > 0);
        for (const name of names) has(tokenize(prefix + name), name, scope);
    }
    has(tokenize('@game(title: "Demo")'), "game", "entity.name.function.decorator.compiler");
    has(tokenize("from std.game.d3 import Mesh"), "d3", "support.module.veloplay");
    has(tokenize('f"{Color.Gold}"'), "Gold", "support.constant.color.veloplay");
    has(tokenize('"sfx.jump() @game"'), "sfx.jump() @game", "string.quoted");
    has(tokenize("# Color.Gold"), "# Color.Gold", "comment.line");
    assert.ok(!tokenize("Colorish.White sfx.jumper()").some(t =>
        t.scopes.some(scope => scope.startsWith("support.function.veloplay") || scope.startsWith("support.constant.color.veloplay"))));
});

test("indentation recognizes blocks with trailing comments and ignores quoted colons", () => {
    const config = require("../language-configuration.json");
    const increase = new RegExp(config.indentationRules.increaseIndentPattern);
    const decrease = new RegExp(config.indentationRules.decreaseIndentPattern);
    for (const line of ['if name == "#":  # explanation', "fn main():", "    items = ["]) {
        assert.ok(increase.test(line), line);
    }
    for (const line of ["# ignore:", '    let a = "example:"', "    let x = 42 # comment:"]) {
        assert.ok(!increase.test(line), line);
    }
    for (const line of ["    else:", "    elif ok:", "    catch error:", "    ]"]) {
        assert.ok(decrease.test(line), line);
    }
});

test("contributed assets use the project icons and each snippet has a unique trigger", () => {
    const defs = manifest.contributes;
    const root = path.join(__dirname, "..");
    const themePath = path.resolve(root, defs.iconThemes[0].path);
    const theme = require(themePath);
    const icon = theme.iconDefinitions[theme.fileExtensions.vl].iconPath;
    assert.ok(defs.languages[0].extensions.includes(".vl"));
    assert.ok(defs.languages[0].extensions.includes(".vlh"));
    assert.notEqual(theme.fileExtensions.vlh, theme.fileExtensions.vl);
    const header = theme.iconDefinitions[theme.fileExtensions.vlh].iconPath;
    assert.notEqual(header, icon);
    for (const file of [path.resolve(root, manifest.icon), ...[icon, header].map(f => path.resolve(path.dirname(themePath), f))]) {
        assert.deepEqual(fs.readFileSync(file), fs.readFileSync(path.resolve(root, "../../assets/icons", path.basename(file))));
    }
    const snippets = Object.values(require(path.resolve(root, defs.snippets[0].path)));
    assert.equal(new Set(snippets.map(s => s.prefix)).size, snippets.length);
    assert.ok(snippets.every(s => s.body.length > 0));
});
