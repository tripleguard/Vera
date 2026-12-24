import { tr } from "./i18n";
// Allocate pixels only where a stroke exists; keep the original drawing resolution.
const TILE_SIZE = 512;
const PREFIX = 'vera-tiles:1:';
type Point = { x: number; y: number };
type Tile = { x: number; y: number; canvas: HTMLCanvasElement; version: number; encoded?: string };

function loadImage(source: string): Promise<HTMLImageElement> {
    return new Promise((resolve, reject) => {
        const image = new Image();
        image.onload = () => resolve(image);
        image.onerror = () => reject(new Error(tr("Не удалось прочитать рисунок")));
        image.src = source;
    });
}

function encode(canvas: HTMLCanvasElement): Promise<string> {
    return new Promise((resolve, reject) => canvas.toBlob(blob => {
        if (!blob) { reject(new Error(tr("Не удалось сохранить рисунок"))); return; }
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(blob);
    }, 'image/png'));
}

export class TiledDrawing {
    width: number;
    height: number;
    loading = false;
    private tiles = new Map<string, Tile>();
    private revision = 0;

    constructor(width: number, height: number) { this.width = width; this.height = height; }
    resize(width: number, height: number) {
        this.width = Math.max(this.width, width);
        this.height = Math.max(this.height, height);
    }
    get allocatedPixels() { return this.tiles.size * TILE_SIZE * TILE_SIZE; }
    clear() { this.revision++; this.loading = false; this.tiles.clear(); }

    private tile(x: number, y: number): Tile {
        const key = `${x},${y}`;
        let tile = this.tiles.get(key);
        if (!tile) {
            const canvas = document.createElement('canvas');
            canvas.width = canvas.height = TILE_SIZE;
            tile = { x, y, canvas, version: 0 };
            this.tiles.set(key, tile);
        }
        return tile;
    }

    stroke(from: Point, to: Point, width: number, color: string, erase: boolean) {
        if (this.loading) return;
        this.revision++;
        const margin = width / 2 + 2;
        const left = Math.max(0, Math.floor((Math.min(from.x, to.x) - margin) / TILE_SIZE));
        const top = Math.max(0, Math.floor((Math.min(from.y, to.y) - margin) / TILE_SIZE));
        const right = Math.min(Math.ceil(this.width / TILE_SIZE) - 1, Math.floor((Math.max(from.x, to.x) + margin) / TILE_SIZE));
        const bottom = Math.min(Math.ceil(this.height / TILE_SIZE) - 1, Math.floor((Math.max(from.y, to.y) + margin) / TILE_SIZE));
        for (let y = top; y <= bottom; y++) for (let x = left; x <= right; x++) {
            if (erase && !this.tiles.has(`${x},${y}`)) continue;
            const tile = this.tile(x, y);
            const ctx = tile.canvas.getContext('2d')!;
            ctx.save();
            ctx.translate(-x * TILE_SIZE, -y * TILE_SIZE);
            ctx.globalCompositeOperation = erase ? 'destination-out' : 'source-over';
            ctx.lineCap = ctx.lineJoin = 'round';
            ctx.strokeStyle = ctx.fillStyle = color;
            ctx.lineWidth = width;
            ctx.beginPath();
            if (from.x === to.x && from.y === to.y) {
                ctx.arc(to.x, to.y, width / 2, 0, Math.PI * 2);
                ctx.fill();
            } else {
                ctx.moveTo(from.x, from.y); ctx.lineTo(to.x, to.y); ctx.stroke();
            }
            ctx.restore();
            tile.version++;
            tile.encoded = undefined;
        }
    }

    render(ctx: CanvasRenderingContext2D, sourceWidth: number, sourceHeight: number, width: number, height: number) {
        ctx.save();
        ctx.scale(width / sourceWidth, height / sourceHeight);
        for (const tile of this.tiles.values()) {
            if (tile.x * TILE_SIZE < sourceWidth && tile.y * TILE_SIZE < sourceHeight)
                ctx.drawImage(tile.canvas, tile.x * TILE_SIZE, tile.y * TILE_SIZE);
        }
        ctx.restore();
    }

    async serialize(): Promise<string> {
        const width = this.width, height = this.height;
        // Start each PNG snapshot before yielding, so a later stroke cannot mix versions.
        const snapshots = [...this.tiles.values()].map(tile => {
            const version = tile.version;
            const data = tile.encoded ? Promise.resolve(tile.encoded) : encode(tile.canvas).then(value => {
                if (tile.version === version) tile.encoded = value;
                return value;
            });
            return data.then(value => [tile.x, tile.y, value]);
        });
        return PREFIX + JSON.stringify({ width, height, tiles: await Promise.all(snapshots) });
    }

    async load(source: string): Promise<void> {
        const revision = ++this.revision;
        this.loading = true;
        const next = new TiledDrawing(this.width, this.height);
        try {
            if (source.startsWith(PREFIX)) {
                const stored = JSON.parse(source.slice(PREFIX.length));
                if (!Array.isArray(stored.tiles) || !Number.isSafeInteger(stored.width) || !Number.isSafeInteger(stored.height)
                    || stored.width <= 0 || stored.height <= 0) throw new Error(tr("Повреждён рисунок"));
                next.resize(stored.width, stored.height);
                for (const [x, y, data] of stored.tiles) {
                    if (!Number.isSafeInteger(x) || !Number.isSafeInteger(y) || x < 0 || y < 0
                        || x * TILE_SIZE >= stored.width || y * TILE_SIZE >= stored.height
                        || typeof data !== 'string' || !data.startsWith('data:image/png;base64,')) throw new Error(tr("Повреждён фрагмент рисунка"));
                    const image = await loadImage(data);
                    const tile = next.tile(x, y);
                    tile.canvas.getContext('2d')!.drawImage(image, 0, 0);
                    tile.encoded = data;
                }
            } else {
                // Existing PNG notes remain readable at their original resolution.
                const image = await loadImage(source);
                next.resize(image.naturalWidth, image.naturalHeight);
                for (let y = 0; y < image.naturalHeight; y += TILE_SIZE)
                    for (let x = 0; x < image.naturalWidth; x += TILE_SIZE) {
                        const tile = next.tile(x / TILE_SIZE, y / TILE_SIZE);
                        const ctx = tile.canvas.getContext('2d', { willReadFrequently: true })!;
                        ctx.drawImage(image, -x, -y);
                        const pixels = ctx.getImageData(0, 0, TILE_SIZE, TILE_SIZE).data;
                        let ink = false;
                        for (let p = 0; p < pixels.length; p += 4) {
                            if (pixels[p + 3] && (pixels[p] < 255 || pixels[p + 1] < 255 || pixels[p + 2] < 255)) { ink = true; break; }
                        }
                        if (!ink) next.tiles.delete(`${x / TILE_SIZE},${y / TILE_SIZE}`);
                    }
            }
            if (this.revision === revision) {
                this.resize(next.width, next.height);
                this.tiles = next.tiles;
            }
        } finally { if (this.revision === revision) this.loading = false; }
    }
}
