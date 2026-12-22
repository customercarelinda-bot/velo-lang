const fs = require("node:fs/promises");
const path = require("node:path");
const { createVSIX } = require("@vscode/vsce");
const { version } = require("../package.json");

async function main() {
    if (process.env.VELO_RELEASE_VERSION !== undefined && process.env.VELO_RELEASE_VERSION !== version) {
        throw new Error("VELO_RELEASE_VERSION must match the injected extension version");
    }
    // vsce only discovers license files inside the extension directory.
    const cwd = path.resolve(__dirname, "..");
    const license = path.join(cwd, "LICENSE.txt");
    await fs.copyFile(path.resolve(cwd, "../../LICENSE"), license, fs.constants.COPYFILE_EXCL);
    try {
        await createVSIX({
            cwd,
            packagePath: path.join(cwd, `velo-lang-${version}.vsix`),
            preRelease: version.includes("-rc."),
        });
    } finally {
        await fs.unlink(license);
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
