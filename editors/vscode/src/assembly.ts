import * as path from "node:path";

interface Routine {
    name: string;
    line: number;
    indent: number;
}

// Follow logical lines so a dedented closing bracket or text inside a
// multiline string never changes the enclosing routine.
export function functionAt(source: string, caret: number): Routine | undefined {
    const stack: Routine[] = [];
    const lines = source.split(/\r?\n/);
    let multiline = false;
    let depth = 0;
    let target = caret;
    for (let i = 0; i <= target && i < lines.length; i++) {
        const line = lines[i]!;
        const text = line.trimStart();
        if (!multiline && !depth && text && !text.startsWith("#")) {
            const indent = line.length - text.length;
            while (stack.length && stack[stack.length - 1]!.indent >= indent) stack.pop();
            if (i === target && text.startsWith("@")) target++;
            const name = /^(?:(?:pub|async|comptime|unsafe)\s+)*fn\s+([^\s(\[]+)/.exec(text)?.[1];
            if (name) stack.push({ name, line: i + 1, indent });
        }
        const tokens = /"""|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|#|[()[\]{}]/g;
        let match;
        while ((match = tokens.exec(line))) {
            const token = match[0];
            if (token === '"""') multiline = !multiline;
            else if (multiline) continue;
            else if (token === "#") break;
            else if ("([{".includes(token)) depth++;
            else if (")]}".includes(token)) depth = Math.max(0, depth - 1);
        }
    }
    return stack.at(-1);
}

// The compiler identifies each monomorphization by a source location, even
// when methods share names, nested functions are lifted or symbols are mangled.
export function selectAssembly(listing: string, file: string, line: number, cwd: string): string {
    const results: string[] = [];
    for (const section of listing.replace(/\r\n/g, "\n").split(/(?=^# Velo function )/m)) {
        const header = /^# Velo function (.+)\n# source (.+):(\d+):\d+\n/.exec(section);
        if (!header || Number(header[3]) !== line || /\$lambda\d+$/.test(header[1]!)) continue;
        if (path.relative(file, path.resolve(cwd, header[2]!)) !== "") continue;
        const disassembly = section.indexOf("# x86-64 disassembly");
        results.push((disassembly < 0 ? section : header[0] + section.slice(disassembly)).trimEnd());
    }
    return results.join("\n\n");
}
