/** Fetch the optional offline English ASR assets from the pinned upstream revision. */
const fs = require('node:fs/promises');
const path = require('node:path');
const crypto = require('node:crypto');

const name = 'sherpa-onnx-streaming-zipformer-en-20M-2023-02-17';
const root = path.resolve(__dirname, '..', name);
const url = 'https://huggingface.co/csukuangfj/' + name + '/resolve/d42f2d9f7ca24806fb667456a18a9f1b60f70d16/';
const files = [
    ['encoder.onnx', url + 'encoder-epoch-99-avg-1.int8.onnx', '3810755ce7c3ab26b42a8bcf39d191308fa27fb0f53358823ba46141d03b7eb3'],
    ['decoder.onnx', url + 'decoder-epoch-99-avg-1.onnx', '45a7f940ecfb53d89fa270ad11b88b961e53a317203eb24b1c8e95ed208b0f30'],
    ['joiner.onnx', url + 'joiner-epoch-99-avg-1.int8.onnx', 'e085d73b593cf9b0707f370dbd656d58327d3fe36d80d849202ef81df02cb01e'],
    ['tokens.txt', url + 'tokens.txt', '49e3c2646595fd907228b3c6787069658f67b17377c60aeb8619c4551b2316fb'],
    ['README.md', url + 'README.md', '505f6b0e8a39f066a0794c4fb0b5689533d3bcd9d1dc5e5f47ccffeef1af9877'],
    ['LICENSE', 'https://www.apache.org/licenses/LICENSE-2.0.txt', 'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30'],
];
const hash = data => crypto.createHash('sha256').update(data).digest('hex');
async function main() {
    await fs.mkdir(root, { recursive: true });
    if (await fs.realpath(root) !== root) throw Error('Refusing to populate a redirected model directory');
    for (const [file, source, expected] of files) {
        const destination = path.join(root, file);
        const existing = await fs.lstat(destination).catch(e => {
            if (e.code !== 'ENOENT') throw e;
            return null;
        });
        if (existing) {
            if (!existing.isFile() || hash(await fs.readFile(destination)) !== expected) {
                throw Error('Existing file does not match the pinned model: ' + file);
            }
        } else {
            const response = await fetch(source, { signal: AbortSignal.timeout(180000) });
            if (!response.ok) throw Error('Download failed: ' + file + ' (' + response.status + ')');
            const data = Buffer.from(await response.arrayBuffer());
            if (hash(data) !== expected) throw Error('Checksum mismatch: ' + file);
            await fs.writeFile(destination, data, { flag: 'wx' });
        }
        console.log('Verified ' + file);
    }
}
main().catch(e => { console.error(e.message); process.exitCode = 1; });