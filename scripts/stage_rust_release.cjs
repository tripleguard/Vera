const fs = require('node:fs/promises');
const { createReadStream } = require('node:fs');
const { spawnSync } = require('node:child_process');
const { homedir } = require('node:os');
const path = require('node:path');

const repo = path.resolve(__dirname, '..');
const sttModel = 'sherpa-onnx-streaming-zipformer-small-ru-vosk-2025-08-16';
const sttEnglish = 'sherpa-onnx-streaming-zipformer-en-20M-2023-02-17';
const marker = '.staged-by-vera';
const nativeRoot = 'app/resources/backend';
const libraries = {
    'onnxruntime.dll': `${nativeRoot}/_internal/sherpa_onnx/lib/onnxruntime.dll`,
    'libportaudio64bit.dll': `${nativeRoot}/_internal/_sounddevice_data/portaudio-binaries/libportaudio64bit.dll`,
    'sherpa-onnx-c-api.dll': 'stt/_internal/sherpa_onnx/lib/sherpa-onnx-c-api.dll',
};

function fold(data) {
    return Buffer.from(data.toString('latin1').toLowerCase(), 'latin1');
}

function auditNeedles() {
    const email = spawnSync('git', ['config', '--get', 'user.email'], { cwd: repo, windowsHide: true,
        encoding: 'utf8', timeout: 5000 }).stdout?.trim();
    const values = [repo, homedir(), process.env.CARGO_HOME].filter(Boolean)
        .flatMap(value => [value, value.replaceAll('\\', '/')]);
    if (email?.length >= 6) values.push(email);
    for (const name of ['GITHUB_TOKEN', 'OPENAI_API_KEY', 'TELEGRAM_API_HASH', 'TELEGRAM_API_ID', 'VERA_API_TOKEN']) {
        const value = process.env[name]?.trim();
        if (value?.length >= 8) values.push(value);
    }
    return [...new Set(values)].flatMap(value => ['utf8', 'utf16le'].map(encoding => fold(Buffer.from(value, encoding))));
}

async function copyAndAudit(source, target, needles) {
    const metadata = await fs.lstat(source);
    if (!metadata.isFile()) throw new Error(`Expected a regular release input at ${source}`);
    await fs.mkdir(path.dirname(target), { recursive: true });
    await fs.copyFile(source, target);
    const overlap = Math.max(...needles.map(needle => needle.length)) - 1;
    let tail = Buffer.alloc(0);
    for await (const chunk of createReadStream(target, { highWaterMark: 1024 * 1024 })) {
        const payload = fold(Buffer.concat([tail, chunk]));
        if (needles.some(needle => payload.includes(needle))) {
            throw new Error(`Local path or secret found in release file ${path.basename(target)}`);
        }
        tail = overlap > 0 ? payload.subarray(-overlap) : Buffer.alloc(0);
    }
    return metadata.size;
}

async function stage(binary) {
    if (!binary) throw new Error('Usage: node scripts/stage_rust_release.cjs <Vera.exe>');
    const build = path.join(await fs.realpath(repo), 'build');
    if (await fs.realpath(build) !== build) {
        throw new Error('The build directory must be inside the Vera checkout');
    }
    const target = path.join(build, 'rust-release');
    let targetExists = false;
    try {
        const stat = await fs.lstat(target);
        if (!stat.isDirectory() || (await fs.realpath(target)) !== target
            || !(await fs.lstat(path.join(target, marker))).isFile()) {
            throw new Error('Refusing to replace unrecognized staging directory');
        }
        targetExists = true;
    } catch (error) {
        if (error.code !== 'ENOENT' || (await fs.lstat(target).catch(() => undefined))) throw error;
    }
    const native = path.resolve(process.env.VERA_VOICE_NATIVE_SOURCE || path.join(build, 'native-voice'));
    const defaultTts = path.join(build, 'supertonic3');
    const tts = path.resolve(process.env.VERA_SUPERTONIC_SOURCE || process.env.VERA_PILOT_SUPERTONIC_SOURCE
        || ((await fs.stat(defaultTts).catch(() => undefined))?.isDirectory() ? defaultTts : path.join(homedir(), '.cache/supertonic3')));
    const sources = [
        [path.resolve(binary), 'app/Vera.exe'], [path.join(repo, 'vera.ico'), 'app/vera.ico'],
        [path.join(repo, 'timer.mp3'), `${nativeRoot}/timer.mp3`],
    ];
    for (const [file, dest] of Object.entries(libraries)) sources.push([path.join(native, file), dest]);
    for (const file of ['msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll']) {
        sources.push([path.join(build, 'msvc-runtime', file), `${nativeRoot}/msvc/${file}`]);
    }
    for (const file of ['conpty.dll', 'OpenConsole.exe']) {
        sources.push([path.join(build, 'conpty/x64', file), `app/resources/conpty/${file}`]);
    }
    for (const file of ['encoder.onnx', 'decoder.onnx', 'joiner.onnx', 'tokens.txt', 'README.md']) {
        sources.push([path.join(repo, sttModel, file), `stt/${sttModel}/${file}`]);
    }
    for (const file of ['encoder.onnx', 'decoder.onnx', 'joiner.onnx', 'tokens.txt', 'README.md', 'LICENSE']) {
        sources.push([path.join(repo, sttEnglish, file), `stt/${sttEnglish}/${file}`]);
    }
    const ttsFiles = ['config.json', 'LICENSE', 'onnx/duration_predictor.onnx', 'onnx/text_encoder.onnx',
        'onnx/vector_estimator.onnx', 'onnx/vocoder.onnx', 'onnx/tts.json', 'onnx/unicode_indexer.json'];
    for (let number = 1; number <= 5; number++) ttsFiles.push(`voice_styles/F${number}.json`);
    for (const file of ttsFiles) sources.push([path.join(tts, file), `tts/${file}`]);

    const temporary = await fs.mkdtemp(path.join(build, '.vera-release-'));
    const candidate = path.join(temporary, 'candidate');
    const previous = path.join(temporary, 'previous');
    try {
        const needles = auditNeedles();
        let bytes = 0;
        for (const [source, dest] of sources) bytes += await copyAndAudit(source, path.join(candidate, dest), needles);
        await fs.writeFile(path.join(candidate, marker), '', { flag: 'wx' });
        if (targetExists) await fs.rename(target, previous);
        try {
            await fs.rename(candidate, target);
        } catch (error) {
            if (targetExists) {
                try {
                    await fs.rename(previous, target);
                } catch {
                    throw new Error(`Staging could not be restored. Previous files are at ${previous}`, { cause: error });
                }
            }
            throw error;
        }
        if (targetExists) await fs.rm(previous, { recursive: true });
        console.log(`[RELEASE AUDIT] OK: ${sources.length} files, ${(bytes / 2 ** 20).toFixed(1)} MiB (${target})`);
    } finally {
        if (!(await fs.lstat(previous).catch(() => undefined))) await fs.rm(temporary, { recursive: true, force: true });
    }
}

stage(process.argv[2]).catch(error => {
    console.error(`[VERA RELEASE] ${error.message}`);
    process.exitCode = 1;
});
