function browserPage(request, deadline, revision) {
    if (Date.now() >= deadline) return { code: 'expired' };

    const root = document.body;
    const compact = (value, limit) => String(value ?? '').slice(0, limit * 3).replace(/\s+/g, ' ').trim().slice(0, limit);
    const excluded = 'script,style,noscript,template,svg,iframe,[hidden],[inert],[aria-hidden="true"]';
    const searchField = 'input[type="search"],input[role="searchbox"],textarea[role="searchbox"],form[role="search"] input[type="text"],form[role="search"] input:not([type]),form[role="search"] textarea';
    const labelText = (node, limit, visibleOnly = false, strict = false, markTruncated = () => {}, skipSelector = excluded) => {
        let text = '', child = node.firstChild, count = 0, clipped = false;
        // Bound actual visited nodes, not just accepted ones in a TreeWalker.
        while (child && count++ < 48 && text.length < limit * 2) {
            const skip = child.nodeType === Node.ELEMENT_NODE && child.matches(skipSelector);
            if (!skip) {
                if (child.nodeType === Node.TEXT_NODE && (!visibleOnly || (child.parentElement && (request.workflow ? publicVisible(child.parentElement) : visible(child.parentElement))))) {
                    const value = child.nodeValue || '';
                    if (strict && text.length + value.length > limit) return null;
                    clipped ||= value.length > limit;
                    text += value.slice(0, limit);
                }
                if (child.firstChild) {child = child.firstChild;continue;}
            }
            while (child !== node && !child.nextSibling) child = child.parentNode;
            child = child === node ? null : child.nextSibling;
        }
        clipped ||= !!child || compact(text,limit+1).length > limit;
        if (clipped) {
            if (strict) return null;
            markTruncated();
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
    const publicVisible = node => visible(node) && (!node.checkVisibility || node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}));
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
        if (typeof raw !== "string" || raw.length > 2048) return false;
        try {
            const url = new URL(raw, location.href);
            return /^https?:$/.test(url.protocol) && !url.username && !url.password
                && !/(?:^|\/)(?:login|signin|sign-in|logout|signout|delete|remove|checkout|purchase|authorize|oauth|sorry|consent)(?:\/|$)/i.test(url.pathname);
        } catch { return false; }
    };

    // Use bounded accessible names, never values in form controls or hidden text.
    // The full bounded name is part of the capability; the label transmitted to
    // the model is its compact 100-character representation.
    const semanticName = node => {
        const ids = node.getAttribute('aria-labelledby');
        if (ids?.trim()) {
            if (ids.length > 512) return null;
            const names = ids.trim().split(/\s+/);
            if (names.length > 8) return null;
            const labels = names.map(id => document.getElementById(id));
            // Partial/hidden accessible names cannot identify a visible control.
            if (labels.some(el => !el || !publicVisible(el) || el.closest(excluded))) return null;
            const texts = labels.map(el => labelText(el, 512, true, true));
            if (texts.some(t => t === null)) return null;
            const text = texts.join(' ').trim();
            return text && text.length <= 512 ? text : null;
        }
        let name = node.getAttribute('aria-label');
        if (!name && node.labels?.[0] && publicVisible(node.labels[0]) && !node.labels[0].closest(excluded)) {
            name = labelText(node.labels[0], 512, true, true);
            if (name === null) return null;
        }
        name ||= node.getAttribute('placeholder') || node.getAttribute('title');
        if (!name) name = node.matches(searchField) ? 'Поиск' : labelText(node, 512, true, true);
        return name && name.length <= 512 ? compact(name, 512) : null;
    };
    const workflowControl = node => {
        if (!node.isConnected || node.closest(excluded) || !publicVisible(node)
            || node.matches(':disabled,[aria-disabled="true"]')) return null;
        const key = semanticName(node);
        if (!key) return null;
        const base = {node, parent:node.parentElement, key, name:compact(key,100)};
        if (node.matches('[role="tab"]')) {
            const tab = tabControl(node);
            return tab ? {...base,kind:'tab',panel:tab.panel,target:tab.href,radio:tab.radio,
                previous:tab.previous,selected:!!(tab.radio?.checked || tab.href === location.href)} : null;
        }
        if (node.matches('a[href]')) {
            return !node.hasAttribute('download') && safeLink(node.href) ? {...base,kind:'link',href:node.href} : null;
        }
        if (node.matches('details > summary:first-of-type')) {
            return {...base,kind:'disclosure',owner:node.parentElement,open:node.parentElement.open};
        }
        if (node.matches(searchField) && !node.readOnly && node.form?.method === 'get' && node.name && node.name.length <= 128) {
            if (node.form.action.length > 2048) return null;
            let target;
            try {target = new URL(node.form.action,location.href);} catch {return null;}
            return target.origin === location.origin && safeLink(target.href)
                ? {...base,kind:'search',form:node.form,target:target.href,field:node.name,type:node.type} : null;
        }
        return null;
    };
    const sameControl = (old, next) => !!next && Object.keys(old).length === Object.keys(next).length
        && Object.keys(old).every(k => old[k] === next[k]);
    const sameScope = old => old?.workflow && old.url === location.href && old.document === request.document;
    if (request.workflow && request.location !== location.href) return {code:'stale_document'};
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
        // This distinct code is issued before any click side effect; document/lifecycle
        // races after dispatch retain the terminal stale_element code.
        const stale = {code:request.workflow && request.op === 'click' ? 'stale_ref' : 'stale_element'};
        const snapshot = globalThis.veraBrowserSnapshot;
        if (request.workflow && !sameScope(snapshot)) return {code:'stale_document'};
        if (!snapshot || snapshot.url !== location.href || (request.workflow && !snapshot.active)) return stale;
        const invalidate = () => {
            if (request.workflow) snapshot.active = false;
            else globalThis.veraBrowserSnapshot = null;
        };
        if (request.op === 'scroll') {
            if (!snapshot.workflow || !request.workflow || !['down','up'].includes(request.direction)) return { code: 'needs_user' };
            const box = scrollRoot();
            if (!box || box !== snapshot.scroller) return stale;
            const old = box.scrollTop;
            box.scrollBy({top: (request.direction === 'up' ? -1 : 1) * Math.max(1, Math.floor(box.clientHeight * 0.9)), behavior:'instant'});
            invalidate();
            globalThis.veraBrowserFocus = {url:location.href,document:request.document,viewport:true};
            return { code: Math.abs(box.scrollTop - old) >= 1 ? 'changed' : 'no_progress' };
        }
        const entry = snapshot.elements.get(request.element);
        if (!entry) return stale;
        const live = request.workflow ? workflowControl(entry.node) : null;
        if (request.workflow ? !sameControl(entry,live)
            : !entry.node.isConnected || !visible(entry.node) || describe(entry.node) !== entry.name) return stale;
        const { node, kind } = entry;
        if (node.matches(':disabled,[aria-disabled="true"], [inert] *')) return { code: 'needs_user' };
        if (request.op === 'click') {
            if (request.preview) {
                if (location.href !== request.preview || kind !== 'button' || node.form) return {code:'needs_user'};
                invalidate();
                node.click();
                return {code:'changed'};
            }
            if (kind === 'link') {
                if (node.href !== entry.href) return stale;
                if (node.hasAttribute('download') || (request.workflow && !safeLink(node.href))) return { code: 'needs_user' };
                invalidate();
                return { navigate: node.href };
            }
            if (kind === 'disclosure' && node.matches('details > summary:first-of-type')) {
                node.parentElement.open = !node.parentElement.open;
                invalidate();
                return { code: 'changed' };
            }
            if (request.workflow && kind === 'tab') {
                const tab = {panel:live.panel,href:live.target,radio:live.radio,previous:live.previous};
                if (tab.href) {
                    if (tab.href === location.href) return {code:'no_progress'};
                    invalidate();
                    return {navigate:tab.href};
                }
                if (tab.radio.checked) return {code:'no_progress'};
                // Native :checked selects the panel. Never dispatch click/change or
                // manually expose hidden DOM as if an application switched a tab.
                const wasVisible = visible(tab.panel);
                if (wasVisible || !tab.previous) return {code:'needs_user'};
                tab.radio.checked = true;
                if (!visible(tab.panel)) { tab.previous.checked = true; return {code:'needs_user'}; }
                invalidate();
                globalThis.veraBrowserFocus = {url:location.href,document:request.document,panel:tab.panel};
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
                invalidate();
                return { navigate: target.href };
            }
            const prototype = node instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
            const setter = Object.getOwnPropertyDescriptor(prototype, 'value').set;
            setter.call(node, request.text);
            node.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
            node.dispatchEvent(new Event('change', { bubbles: true }));
            invalidate();
            return { code: 'changed' };
        }
        return { code: 'needs_user' };
    }

    if (!root || document.readyState === 'loading') return { code: 'loading' };
    const query = compact(request.query, 120).toLowerCase();

    if (request.workflow) {
        const MAX_TEXT = 1200, MAX_FACTS = 1050, MAX_REFS = 22, MAX_NODES = 2400, MAX_LINES = 22;
        const previous = globalThis.veraBrowserSnapshot;
        const oldByNode = new Map(sameScope(previous) ? [...previous.elements].map(([id,e]) => [e.node,[id,e]]) : []);
        // Only the latest bounded registry can supply old IDs. Omitted nodes
        // never reclaim their old IDs, even when re-observed later.
        const counter = globalThis.veraBrowserRefCounter ??= {prefix:revision.toString(36),next:0};
        const elements = new Map(), refs = [], controlLines = [], lines = [], facts = [];
        const scroller = scrollRoot();
        const priorFocus = globalThis.veraBrowserFocus;
        const focus = priorFocus?.url === location.href && priorFocus.document === request.document ? priorFocus : null;
        const viewport = focus?.viewport && (scroller !== document.scrollingElement && scroller
            ? scroller.getBoundingClientRect() : {top:0,bottom:innerHeight});
        const inViewport = node => {
            const rect = node.getBoundingClientRect();
            return rect.bottom > Math.max(0,viewport.top) && rect.top < Math.min(innerHeight,viewport.bottom)
                && rect.right > 0 && rect.left < innerWidth;
        };
        const selected = document.querySelector(':target[role="tabpanel"]');
        const sections = [...new Set([focus?.panel?.isConnected && visible(focus.panel) && focus.panel,
            selected && visible(selected) && selected, document.querySelector('main,[role="main"],article'),root].filter(node => node && !node.closest(excluded)))];
        const controlNodes = `a[href],[role="tab"],summary,${searchField}`;
        const headingNodes = 'h1,h2,h3,h4,h5,h6,[role="heading"]';
        const regionNodes = 'main,[role="main"],article,section,[role="region"],[role="tabpanel"],nav,[role="navigation"]';
        const factNodes = 'p,li,tr,dt,dd,pre';
        const nonFact = 'a,button,form,label,summary,nav,header,footer,h1,h2,h3,h4,h5,h6,[role="navigation"],[role="heading"],[role="button"],[role="link"],[role="tab"],[role="searchbox"]';
        const leafNodes = 'main,[role="main"],article,section,div,span';
        const pruned = excluded + ',[data-text-ad],[data-ad-slot],#tads,#bottomads';
        const finished = new Set();
        let scanned = 0, textSize = 0, factsSize = 0, truncated = !!query || !!viewport;
        const markTruncated = () => {truncated = true;};
        const append = (line, collection, size, limit, maxCount) => {
            if (collection.length >= maxCount || size + line.length + 1 > limit) { truncated = true; return size; }
            collection.push(line);
            return size + line.length + 1;
        };
        // One bounded, stack-free walk, including rejected nodes. Main/panel
        // content wins over surrounding chrome; don't walk the same subtree twice.
        for (const section of sections) {
            // Heading hints stay local to the same observed region and walk.
            // No subtree lookup or heading-based action capability is added.
            const headings = new WeakMap();
            const regionOf = node => node.closest(regionNodes) || section;
            let node = section;
            while (node && scanned < MAX_NODES) {
                if (refs.length === MAX_REFS && (lines.length === MAX_LINES || MAX_TEXT-textSize < 45)
                    && (facts.length === MAX_LINES || MAX_FACTS-factsSize < 45)) {truncated = true; break;}
                ++scanned;
                const skip = finished.has(node) || node.matches(pruned);
                if (!skip) {
                    const leaf = !node.firstElementChild && node.matches(leafNodes)
                        && node.closest("main,[role=main],article") && !node.closest(`${nonFact},${factNodes},${headingNodes}`);
                    if ((leaf || node.matches(`${controlNodes},${headingNodes},${factNodes}`)) && (!viewport || inViewport(node)) && publicVisible(node)) {
                        if (node.matches(controlNodes)) {
                            const entry = refs.length < MAX_REFS ? workflowControl(node) : (markTruncated(),null);
                            if (entry && (!query || entry.key.toLowerCase().includes(query))) {
                                const old = oldByNode.get(node);
                                const id = old && sameControl(old[1],entry) ? old[0] : `r${counter.prefix}e${++counter.next}`;
                                elements.set(id,entry);
                                if (entry.key.length > 100) truncated = true;
                                const heading = headings.get(regionOf(node));
                                refs.push({element:id,kind:entry.kind,...(entry.key.length <= 100 ? {label:entry.name} : {}),
                                    ...(entry.selected ? {selected:true} : {}),...(heading ? {section:heading} : {})});
                                controlLines.push(`${id} ${entry.kind}: ${entry.name}${entry.selected ? ' [selected]' : ''}`);
                            }
                        } else {
                            const heading = node.matches(headingNodes);
                            if (node.matches('tr') && node.cells.length > 12) markTruncated();
                            const name = node.matches('tr')
                                ? compact(Array.from({length:Math.min(12,node.cells.length)},(_,i)=>node.cells[i])
                                    .filter(publicVisible).map(cell => labelText(cell,100,true,false,markTruncated)).join(' | '),180)
                                : labelText(node,180,true,false,markTruncated);
                            if (heading && name) headings.set(regionOf(node),compact(name,100));
                            if (name && (!leaf || name.length >= 24) && (!query || name.toLowerCase().includes(query))) {
                                const level = Number(node.tagName.slice(1)) || Number(node.getAttribute('aria-level')) || 2;
                                const line = heading ? `H${Math.max(1,Math.min(6,level))}: ${name}` : name;
                                textSize = append(line,lines,textSize,MAX_TEXT,MAX_LINES);
                                if (!heading && !node.closest(nonFact)) {
                                    // A list item or paragraph containing only a link/control
                                    // label isn't source prose. Keep mixed real prose intact.
                                    const prose = node.firstElementChild
                                        ? labelText(node,180,true,false,markTruncated,excluded+','+nonFact) : name;
                                    if (/[\p{L}\p{N}]/u.test(prose))
                                        factsSize = append(name,facts,factsSize,MAX_FACTS,MAX_LINES);
                                }
                                if (name.length >= 180) truncated = true;
                            }
                        }
                    }
                    if (node.firstElementChild) {node = node.firstElementChild;continue;}
                }
                while (node !== section && !node.nextElementSibling) node = node.parentElement;
                if (node === section) {node = null;break;}
                node = node.nextElementSibling;
            }
            if (node) {truncated = true;break;}
            finished.add(section);
        }
        if (!lines.length && !refs.length && !viewport) {
            const section = sections[0];
            const name = section && publicVisible(section) ? labelText(section,320,true,false,markTruncated) : '';
            if (name && (!query || name.toLowerCase().includes(query))) textSize = append(name,lines,textSize,MAX_TEXT,MAX_LINES);
            if (name?.length >= 320) truncated = true;
        }
        // Only disambiguate duplicated display labels with differing region
        // hints; a unique control needs no extra model tokens. Hints never
        // enter the native registry or change exact locator matching.
        const groupKey = ref => JSON.stringify([ref.kind,elements.get(ref.element).name]);
        const groups = new Map();
        for (const ref of refs) {
            const key = groupKey(ref);
            if (!groups.has(key)) groups.set(key,new Set());
            groups.get(key).add(ref.section);
        }
        for (const ref of refs) if (groups.get(groupKey(ref)).size <= 1) delete ref.section;
        // Structured references carry names independently of the text cap.
        // Keep familiar short text lines for local diagnostics/legacy callers.
        for (const line of controlLines) textSize = append(line,lines,textSize,MAX_TEXT,MAX_LINES+MAX_REFS);
        globalThis.veraBrowserSnapshot = {url:location.href,document:request.document,elements,scroller,workflow:true,active:true};
        const reply = { code:'ok', title:compact(document.title,120), text:lines.join('\n'), url:location.href,
            refs, facts:facts.join('\n'), truncated };
        if (scroller && scroller.scrollHeight - scroller.clientHeight > 1)
            reply.scroll = [Math.max(0,Math.round(scroller.scrollTop)),Math.max(0,scroller.scrollHeight-scroller.clientHeight)];
        return reply;
    }
    // Non-workflow preview retains its original observation/probe behavior.
    const content = [];
    const elements = new Map();
    const sections = [document.querySelector('main,[role="main"],article'),root].filter(Boolean);
    const factNodes = 'p,li';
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
            if (seen.has(node) || !node.matches(`a[href],button,[role="tab"],summary,h1,h2,h3,[role="heading"],${factNodes},${searchField}`)) continue;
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
    globalThis.veraBrowserSnapshot = {url:location.href,elements,workflow:false};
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
