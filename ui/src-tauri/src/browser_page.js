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
        // Chromium may assign a layout box inside a closed <details>. The
        // summary is public; descendants aren't evidence until it is expanded.
        for (let d = node.closest('details:not([open])'); d; d = d.parentElement?.closest('details:not([open])')) {
            if (node !== d && !d.querySelector(':scope > summary')?.contains(node)) return false;
        }
        const style = getComputedStyle(node);
        return style.visibility === 'visible' && node.getClientRects().length > 0;
    };
    const describe = node => compact(node.getAttribute('aria-label') || (node.labels?.[0] && labelText(node.labels[0], 100))
        || node.getAttribute('placeholder') || node.getAttribute('title') || (node.matches(searchField) ? 'Поиск' : labelText(node, 100)), 100);

    // ARIA alone cannot prove that a page's JS click handler is read-only.
    // Accept only tab controls with a native, same-document switching mechanism.
    const tabControl = node => {
        if (!node.matches('[role="tab"]') || node.closest('form,dialog,[inert],[contenteditable="true"]')
            || node.matches(':disabled,[aria-disabled="true"]')) return null;
        const list = node.closest('[role="tablist"]');
        const id = node.getAttribute('aria-controls'), panel = id && document.getElementById(id);
        if (!list || !panel || panel.contains(list) || !panel.matches('[role="tabpanel"]')
            || (panel.hasAttribute('aria-labelledby') && !panel.getAttribute('aria-labelledby').split(/\s+/).includes(node.id))) return null;
        if (node.matches('a[href]') && !node.hasAttribute('download')) {
            if (!safeLink(node.href)) return null;
            const url = new URL(node.href);
            if (url.href.split('#')[0] !== location.href.split('#')[0] || !url.hash) return null;
            try { if (decodeURIComponent(url.hash.slice(1)) !== id) return null; } catch { return null; }
            return {panel,href:url.href};
        }
        const radio = node.matches('label') ? node.control : node;
        if (!(radio instanceof HTMLInputElement) || radio.type !== 'radio' || radio.form || !radio.name
            || radio.matches(':disabled,[aria-disabled="true"]') || !list.contains(radio) || panel.hidden
            || panel.getAttribute('aria-hidden') === 'true') return null;
        const group = document.getElementsByName(radio.name);
        if (group.length > 32) return null;
        const peers = Array.from(group).filter(el => el instanceof HTMLInputElement && el.type === 'radio' && !el.form);
        if (peers.length < 2 || !peers.every(el => list.contains(el))) return null;
        return {panel,radio,previous:peers.find(el => el.checked)};
    };
    const scrollRoot = () => {
        const page = document.scrollingElement;
        if (page && page.scrollHeight - page.clientHeight > 1) return page;
        const main = document.querySelector('main,[role="main"]');
        return main && visible(main) && /^(auto|scroll)$/.test(getComputedStyle(main).overflowY)
            && main.scrollHeight - main.clientHeight > 1 ? main : page;
    };
    const safeLink = raw => {
        try {
            const url = new URL(raw, location.href);
            return /^https?:$/.test(url.protocol) && !url.username && !url.password
                && !/(?:^|\/)(?:login|signin|sign-in|logout|signout|delete|remove|checkout|purchase|authorize|oauth|sorry|consent)(?:\/|$)/i.test(url.pathname);
        } catch { return false; }
    };
    if (request.workflow) {
        const challengeNodes=document.querySelectorAll('input[type="password"],#captcha-form,form[action*="/sorry/"],iframe[src*="recaptcha"],form[action*="consent.google"]');
        let challengeVisible=false;
        for (let i=0;i<Math.min(challengeNodes.length,12);i++) if (visible(challengeNodes[i])) {challengeVisible=true;break;}
        const challenge = location.hostname === 'accounts.google.com' || location.hostname === 'consent.google.com'
            || /^\/sorry\//.test(location.pathname)
            || /(?:access denied|forbidden|robot check|captcha|проверка безопасности|доступ запрещ[её]н)/i.test(document.title)
            || challengeVisible;
        if (challenge) return {code:'needs_user'};
    }
    // Keep references in the isolated world. A site cannot replace this registry.
    if (request.op !== 'observe') {
        const snapshot = globalThis.veraBrowserSnapshot;
        if (!snapshot || snapshot.url !== location.href) return { code: 'stale_element' };
        if (request.op === 'scroll') {
            if (!snapshot.workflow || !request.workflow || !['down','up'].includes(request.direction)) return { code: 'needs_user' };
            const box = scrollRoot();
            if (!box || box !== snapshot.scroller) return { code: 'stale_element' };
            const old = box.scrollTop;
            box.scrollBy({top: (request.direction === 'up' ? -1 : 1) * Math.max(1, Math.floor(box.clientHeight * 0.9)), behavior:'instant'});
            globalThis.veraBrowserSnapshot = null;
            globalThis.veraBrowserFocus = { url:location.href, viewport:true };
            return { code: Math.abs(box.scrollTop - old) >= 1 ? 'changed' : 'no_progress' };
        }
        const entry = snapshot.elements.get(request.element);
        if (!entry || (request.workflow && !snapshot.workflow) || !entry.node.isConnected || !visible(entry.node) || describe(entry.node) !== entry.name) {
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
                if (node.hasAttribute('download') || (request.workflow && !safeLink(node.href))) return { code: 'needs_user' };
                return { navigate: node.href };
            }
            if (kind === 'disclosure' && node.matches('details > summary:first-of-type')) {
                node.parentElement.open = !node.parentElement.open;
                globalThis.veraBrowserSnapshot = null;
                return { code: 'changed' };
            }
            if (request.workflow && kind === 'tab') {
                const tab = tabControl(node);
                if (!tab || tab.panel !== entry.panel || tab.href !== entry.target || tab.radio !== entry.radio) return { code:'stale_element' };
                if (tab.href) return tab.href === location.href ? {code:'no_progress'} : {navigate:tab.href};
                if (tab.radio.checked) return {code:'no_progress'};
                // Native :checked selects the panel. Never dispatch click/change or
                // manually expose hidden DOM as if an application switched a tab.
                const wasVisible = visible(tab.panel);
                if (wasVisible || !tab.previous) return {code:'needs_user'};
                tab.radio.checked = true;
                if (!visible(tab.panel)) { tab.previous.checked = true; return {code:'needs_user'}; }
                globalThis.veraBrowserSnapshot = null;
                globalThis.veraBrowserFocus = { url:location.href, panel:tab.panel };
                return {code:'changed'};
            }
            if (kind === 'search') return { code: 'use_fill' };
            return { code: 'needs_user' };
        }
        if (request.op === 'fill' && kind === 'search' && node.matches(searchField) && !node.readOnly) {
            if (request.workflow && !request.submit) return {code:"needs_user"};
            if (request.submit) {
                const form = node.form;
                if (!form || form.method !== 'get' || !node.name) return { code: 'needs_user' };
                const target = new URL(form.action, location.href);
                if (target.origin !== location.origin || (request.workflow && !safeLink(target.href))) return { code: 'needs_user' };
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
    const facts = [];
    const scroller = request.workflow && scrollRoot();
    const focus = request.workflow && globalThis.veraBrowserFocus?.url === location.href ? globalThis.veraBrowserFocus : null;
    const viewport = focus?.viewport && (scroller !== document.scrollingElement && scroller ? scroller.getBoundingClientRect() : {top:0,bottom:innerHeight});
    const inViewport = node => {
        const rect = node.getBoundingClientRect();
        return rect.bottom > Math.max(0,viewport.top) && rect.top < Math.min(innerHeight,viewport.bottom)
            && rect.right > 0 && rect.left < innerWidth;
    };
    const selected = request.workflow && document.querySelector(':target[role="tabpanel"]');
    const sections = [focus?.panel?.isConnected && visible(focus.panel) && focus.panel, selected && visible(selected) && selected,
        document.querySelector('main, [role="main"], article'), root].filter(Boolean);
    const factNodes = request.workflow ? 'p,li,tr,dt,dd,pre' : 'p,li';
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
            if (request.workflow && node.closest("[data-text-ad],[data-ad-slot],#tads,#bottomads")) continue;
            if (seen.has(node) || !node.matches(`a[href],button,[role="tab"],summary,h1,h2,h3,[role="heading"],${factNodes},${searchField}`)) continue;
            if (viewport && !inViewport(node)) continue;
            seen.add(node);
            const tab = request.workflow && tabControl(node);
            const kind = tab && !node.matches(':disabled,[aria-disabled="true"]') ? 'tab'
                : node.matches('[role="tab"]') && request.workflow ? 'button'
                : node.matches('a[href]') ? 'link' : node.matches('button') ? 'button'
                : node.matches('summary') ? 'disclosure' : node.matches(searchField) ? 'search' : '';
            const name = kind ? describe(node) : request.workflow && node.matches('tr')
                ? compact([...node.cells].slice(0,12).filter(visible).map(cell => labelText(cell, 100, true)).join(' | '), 180)
                : labelText(node, 180, !!request.workflow);
            if (!name || (query && !name.toLowerCase().includes(query))) continue;
            if (!visible(node)) continue;
            let line = name;
            if (kind && (!request.workflow || ((kind !== "button") && (kind !== "link" || safeLink(node.href))))) {
                const ref = `r${revision.toString(36)}e${elements.size + 1}`;
                elements.set(ref, { node, kind, name, href: kind === 'link' ? node.href : null, panel:tab?.panel, target:tab?.href, radio:tab?.radio });
                line = `${ref} ${kind}: ${name}${tab && (tab.radio?.checked || tab.href === location.href) ? ' [selected]' : ''}`;
            }
            if (request.workflow && !kind && node.matches(factNodes) && !node.closest("a,nav,header,footer,[role=navigation]") && facts.join("\n").length<1050) facts.push(name);
            content.push(line.slice(0, remaining));
            remaining -= line.length + 1;
        }
    }
    if (content.length === 0 && !viewport) {
        const section = sections[0];
        const text = section && visible(section) ? labelText(section, 320, true) : '';
        if (text && (!query || text.toLowerCase().includes(query))) content.push(text);
    }
    globalThis.veraBrowserSnapshot = { url: location.href, elements, scroller, workflow: !!request.workflow };
    const reply = { code: 'ok', title: compact(document.title, 120), text: content.join('\n') };
    if (request.workflow) {
        if (scroller && scroller.scrollHeight - scroller.clientHeight > 1) {
            reply.scroll = [Math.max(0,Math.round(scroller.scrollTop)),Math.max(0,scroller.scrollHeight - scroller.clientHeight)];
        }
        reply.refs = Array.from(elements, ([element, item]) => ({element, kind:item.kind}));
        reply.facts = facts.join("\n").slice(0,1050);
    }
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
