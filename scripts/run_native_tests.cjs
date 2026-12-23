const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { setTimeout: delay } = require('node:timers/promises');

const repo = path.resolve(__dirname, '..');
const manifest = path.join(repo, 'ui/src-tauri/Cargo.toml');
const build = path.join(repo, 'build');

async function removeTestDirectory(directory) {
    // WebView2 subprocesses can hold cache files briefly after Vera exits.
    for (let attempt = 0; attempt < 20; attempt++) {
        if (!fs.existsSync(directory)) return;
        if (fs.realpathSync(directory) !== path.join(fs.realpathSync(build), path.basename(directory))) {
            throw new Error('Test directory has been replaced');
        }
        try {
            await fs.promises.rm(directory, { recursive: true, force: true });
            return;
        } catch (error) {
            if (attempt === 19 || !['EPERM', 'EBUSY', 'ENOTEMPTY', 'EACCES'].includes(error.code)) throw error;
            await delay(1000);
        }
    }
}

async function run() {
    const metadata = spawnSync('cargo', ['metadata', '--locked', '--offline', '--no-deps',
        '--format-version', '1', '--manifest-path', manifest], {
        cwd: repo, encoding: 'utf8', windowsHide: true,
    });
    if (metadata.error || metadata.status !== 0) {
        throw metadata.error || new Error(metadata.stderr);
    }
    const binary = path.join(JSON.parse(metadata.stdout).target_directory, 'smoke', 'vera.exe');
    fs.accessSync(binary);
    fs.mkdirSync(build, { recursive: true });
    if (fs.realpathSync(build) !== path.join(fs.realpathSync(repo), 'build')) {
        throw new Error('The build directory must be inside the Vera checkout');
    }
    const directory = fs.mkdtempSync(path.join(build, 'vera-smoke-run-'));
    try {
        const result = spawnSync(process.execPath, ['--test', '--test-concurrency=1', ...process.argv.slice(2)], {
            stdio: 'inherit',
            env: { ...process.env, VERA_SMOKE_ROOT: directory, VERA_SMOKE_BINARY: binary },
        });
        if (result.error) throw result.error;
        return result.status ?? 1;
    } finally {
        if (process.env.VERA_KEEP_SMOKE === '1') {
            console.log('Test files:', directory);
        } else {
            // This run owns the directory, including profiles shared by restart tests.
            await removeTestDirectory(directory);
        }
    }
}

run().then(status => {
    process.exitCode = status;
}).catch(error => {
    console.error(error.message);
    process.exitCode = 1;
});
