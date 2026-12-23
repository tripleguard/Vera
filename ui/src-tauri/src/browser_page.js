function browserPage(request, deadline, revision) {
    if (Date.now() >= deadline) return { code: 'expired' };

    const root = document.body;
    const compact = (value, limit) => String(value ?? '').slice(0, limit * 3).replace(/\s+/g, ' ').trim().slice(0, limit);
    const excluded = 'script,style,noscript,template,svg,iframe,[hidden],[inert],[aria-hidden="true"]';
    const searchField = 'input[type="search"],input[role="searchbox"],textarea[role="searchbox"],form[role="search"] input[type="text"],form[role="search"] input:not([type]),form[role="search"] textarea';
    const labelText = (node, limit, visibleOnly = false) => {
        let text = '';
        const walker = document.createTreeWalker(node, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
            acceptNode(child) {
                return child.nodeType === Node.ELEMENT_NODE && child.matches(excluded) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT;
            },
        });
        for (let count = 0, child; count < 48 && text.length < limit * 2 && (child = walker.nextNode()); count++) {
            if (child.nodeType === Node.TEXT_NODE && (!visibleOnly || (child.parentElement && visible(child.parentElement)))) {
                text += (child.nodeValue || '').slice(0, limit);
            }
        }
        return compact(text, limit);
    };
    const visible = node => {
        const style = getComputedStyle(node);
        return style.visibility === 'visible' && node.getClientRects().length > 0;
    };
    const describe = node => compact(node.getAttribute('aria-label') || (node.labels?.[0] && labelText(node.labels[0], 100))
        || node.getAttribute('placeholder') || node.getAttribute('title') || (node.matches(searchField) ? 'Поиск' : labelText(node, 100)), 100);

    // Keep references in the isolated world. A site cannot replace this registry.
    if (request.op !== 'observe') {
        const snapshot = globalThis.veraBrowserSnapshot;
        if (!snapshot || snapshot.url !== location.href) return { code: 'stale_element' };
        const entry = snapshot.elements.get(request.element);
        if (!entry || !entry.node.isConnected || !visible(entry.node) || describe(entry.node) !== entry.name) {
            return { code: 'stale_element' };
        }
        const { node, kind } = entry;
        if (node.matches(':disabled,[aria-disabled="true"], [inert] *')) return { code: 'needs_user' };
        if (request.op === 'click') {
            if (request.preview) {
                if (location.href !== request.preview || kind !== 'button' || node.form) return {code:'needs_user'};
                globalThis.veraBrowserSnapshot = null;
                node.click();
                return {code:'changed'};
            }
            if (kind === 'link') {
                if (node.href !== entry.href) return { code: 'stale_element' };
                if (node.hasAttribute('download')) return { code: 'needs_user' };
                return { navigate: node.href };
            }
            if (kind === 'disclosure' && node.matches('details > summary:first-of-type')) {
                node.parentElement.open = !node.parentElement.open;
                globalThis.veraBrowserSnapshot = null;
                return { code: 'changed' };
            }
            if (kind === 'search') return { code: 'use_fill' };
            return { code: 'needs_user' };
        }
        if (request.op === 'fill' && kind === 'search' && node.matches(searchField) && !node.readOnly) {
            if (request.submit) {
                const form = node.form;
                if (!form || form.method !== 'get' || !node.name) return { code: 'needs_user' };
                const target = new URL(form.action, location.href);
                if (target.origin !== location.origin) return { code: 'needs_user' };
                target.searchParams.set(node.name, request.text);
                return { navigate: target.href };
            }
            const prototype = node instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
            const setter = Object.getOwnPropertyDescriptor(prototype, 'value').set;
            setter.call(node, request.text);
            node.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
            node.dispatchEvent(new Event('change', { bubbles: true }));
            globalThis.veraBrowserSnapshot = null;
            return { code: 'changed' };
        }
        return { code: 'needs_user' };
    }

    if (!root || document.readyState === 'loading') return { code: 'loading' };
    const query = compact(request.query, 120).toLowerCase();
    const content = [];
    const elements = new Map();
    const sections = [document.querySelector('main, [role="main"]'), root].filter(Boolean);
    const seen = new Set();
    let remaining = 1280;
    for (const section of sections) {
        const walker = document.createTreeWalker(section, NodeFilter.SHOW_ELEMENT, {
            acceptNode(node) {
                if (node.matches(excluded)) return NodeFilter.FILTER_REJECT;
                return NodeFilter.FILTER_ACCEPT;
            },
        });
        for (let visited = 0, node; visited < 1800 && remaining >= 45 && content.length < 22 && (node = walker.nextNode()); visited++) {
            if (seen.has(node) || !node.matches(`a[href],button,summary,h1,h2,h3,[role="heading"],p,li,${searchField}`)) continue;
            seen.add(node);
            const kind = node.matches('a[href]') ? 'link' : node.matches('button') ? 'button'
                : node.matches('summary') ? 'disclosure' : node.matches(searchField) ? 'search' : '';
            const name = kind ? describe(node) : labelText(node, 180);
            if (!name || (query && !name.toLowerCase().includes(query))) continue;
            if (!visible(node)) continue;
            let line = name;
            if (kind) {
                const ref = `r${revision.toString(36)}e${elements.size + 1}`;
                elements.set(ref, { node, kind, name, href: kind === 'link' ? node.href : null });
                line = `${ref} ${kind}: ${name}`;
            }
            content.push(line.slice(0, remaining));
            remaining -= line.length + 1;
        }
    }
    if (content.length === 0) {
        const section = sections[0];
        const text = section && visible(section) ? labelText(section, 320, true) : '';
        if (text && (!query || text.toLowerCase().includes(query))) content.push(text);
    }
    globalThis.veraBrowserSnapshot = { url: location.href, elements };
    const reply = { code: 'ok', title: compact(document.title, 120), text: content.join('\n') };
    if (!request.probe) return reply;

    // Run once per local preview document, in the isolated world. No screenshots leave the tab.
    return (async () => {
        const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
        const active = () => Date.now() < deadline && document.visibilityState === 'visible';
        const issue = () => compact(document.documentElement.getAttribute('data-vera-preview-error'), 220);
        const failed = error => ({
            code: document.documentElement.getAttribute('data-vera-preview-kind') === 'resource' ? 'preview_resource' : 'preview_failed',
            error,
        });
        if (!document.documentElement.hasAttribute('data-vera-preview-ready')) return {code:'error',error:'Диагностика страницы недоступна.'};
        await pause(120);
        if (!active()) return {code:'expired'};
        if (issue()) return failed(issue());
        const surfaces = document.getElementsByTagName('canvas');
        let canvas;
        for (let i = 0; i < Math.min(4, surfaces.length); ++i) {
            const node = surfaces[i];
            if (visible(node) && node.clientWidth > 0 && node.clientHeight > 0) { canvas = node; break; }
        }
        if (!canvas) {
            if (!reply.text) reply.text = labelText(root, 320, true);
            if (!reply.text && document.querySelector('img,svg')?.getClientRects().length) reply.text='Видимый графический элемент';
            return reply;
        }
        const buffer = document.createElement('canvas');
        buffer.width = buffer.height = 80;
        const ctx = buffer.getContext('2d',{willReadFrequently:true});
        function sample() {
            if (!ctx || !canvas.width || !canvas.height) return null;
            try {
                ctx.clearRect(0,0,80,80);
                ctx.drawImage(canvas,0,0,80,80);
                return new Uint32Array(ctx.getImageData(0,0,80,80).data.buffer);
            } catch { return null; }
        }
        let frame = sample();
        if (!frame) return {code:'error',error:'Не удалось прочитать кадр canvas.'};
        let painted = frame.some(x => x !== frame[0]);
        let changed = 0;
        // A moving frame alone cannot distinguish steering from an idle animation.
        // Estimate the direction only on flat backgrounds, with no game-specific state.
        function center(pixels) {
            const bg = pixels[0];
            if (pixels[79] !== bg || pixels[6320] !== bg || pixels[6399] !== bg) return null;
            let x = 0, y = 0, count = 0;
            for (let i = 0; i < pixels.length; ++i) {
                if (pixels[i] === bg) continue;
                x += i % 80;
                y += Math.floor(i / 80);
                ++count;
            }
            return count > 0 && count < pixels.length / 2 ? [x/count,y/count] : null;
        }
        let aligned = 0;
        for (const [key,keyCode] of [['ArrowUp',38],['ArrowRight',39]]) {
            if (!active() || !canvas.isConnected) return {code:'stale_element'};
            for (const type of ['keydown','keyup']) {
                canvas.dispatchEvent(new KeyboardEvent(type,{bubbles:true,cancelable:true,key,code:key,keyCode,which:keyCode}));
            }
            await pause(210);
            if (issue()) return failed(key + ' — ' + issue());
            const next = sample();
            if (!next) return {code:'error',error:'Кадр canvas недоступен.'};
            if (next.some((x,i) => x !== frame[i])) changed++;
            const before = center(frame), after = center(next);
            if (before && after) {
                const dx = after[0] - before[0], dy = after[1] - before[1];
                if (key === 'ArrowUp' ? -dy > Math.abs(dx) : dx > Math.abs(dy)) ++aligned;
            }
            painted ||= next.some(x => x !== next[0]);
            frame = next;
        }
        if (!painted) return failed('Canvas пуст или одноцветный после двух проб. Проверь инициализацию и первый кадр.');
        const evidence = 'Canvas ' + canvas.width + '×' + canvas.height + '. После ArrowUp и ArrowRight изменилось кадров: ' + changed + '/2. ' +
            (aligned === 2 ? 'Смещение объектов совпало с обеими стрелками.' : 'Управление не подтверждено, не заявляй о его исправности.');
        reply.text = evidence + '\n' + reply.text;
        return reply;
    })();
}
