// Only on local preview tabs. Record one bounded diagnostic, never send page data via IPC.
(() => {
    if (self !== top || location.hostname !== '127.0.0.1' || !/^\/[a-f0-9]{32}\//.test(location.pathname)) return;
    let first = '';
    function report(message, kind = 'script') {
        if (first) return;
        first = String(message).replace(/\s+/g,' ').slice(0,200);
        const publish = () => {
            document.documentElement?.setAttribute('data-vera-preview-error',first);
            document.documentElement?.setAttribute('data-vera-preview-kind',kind);
        };
        if (document.documentElement) publish();
        else addEventListener('DOMContentLoaded', publish, {once:true});
    }
    addEventListener('error', event => {
        if (event.message) {
            const file = (event.filename || '').split(/[?#]/)[0].split('/').pop().slice(-84);
            report(event.message + ' (' + file + ':' + event.lineno + ':' + event.colno + ')');
        }
        else if (['SCRIPT','LINK','IMG'].includes(event.target?.tagName)) {
            const src = event.target.getAttribute('src') || event.target.getAttribute('href');
            if (src) report('Не загружен ресурс ' + src.split(/[?#]/)[0].slice(0,100), 'resource');
        }
    }, true);
    addEventListener('unhandledrejection', event => report(event.reason?.message || 'Unhandled promise rejection'));
    addEventListener('DOMContentLoaded', () => document.documentElement.setAttribute('data-vera-preview-ready','1'), {once:true});
})();
