const { execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const { createReadStream, readdirSync } = require('node:fs');

async function digest(file) {
    const hash = createHash('sha256');
    for await (const chunk of createReadStream(file)) hash.update(chunk);
    return hash.digest('hex');
}

async function runtimeArchive(root, file) {
    const dlls = readdirSync(root).filter(name =>
        /^(?:ggml|llama|mtmd|libomp).*\.dll$/i.test(name) && name !== 'ggml-vulkan.dll');
    execFileSync('tar.exe', ['-a', '-cf', file, '-C', root, 'llama-server.exe', ...dlls],
        { windowsHide: true, timeout: 90000 });
    return digest(file);
}

module.exports = { digest, runtimeArchive };
