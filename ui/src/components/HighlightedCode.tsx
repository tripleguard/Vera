import { memo, useMemo, type ReactNode } from 'react';
import Prism from 'prismjs';
import 'prismjs/components/prism-python';
import 'prismjs/components/prism-typescript';
import 'prismjs/components/prism-rust';
import 'prismjs/components/prism-json';
import 'prismjs/components/prism-bash';
import 'prismjs/components/prism-powershell';
import 'prismjs/components/prism-sql';

// The entire module is lazy and local. The UI owns its DOM: tokenize only;
// never run Prism's DOM highlighter or insert its HTML.
Prism.manual = true;
function spans(value: string | Prism.Token | (string | Prism.Token)[]): ReactNode {
    if (typeof value === 'string') return value;
    if (Array.isArray(value)) return value.map((v, i) => typeof v === 'string' ? v :
        <span key={i} className={'tok tok-' + v.type}>{spans(v.content)}</span>);
    return <span className={'tok tok-' + value.type}>{spans(value.content)}</span>;
}

export default memo(function HighlightedCode({ source, language }: { source: string; language: string }) {
    return useMemo(() => {
        const grammar = Object.prototype.hasOwnProperty.call(Prism.languages, language) ? Prism.languages[language] : undefined;
        if (!grammar) return source;
        try { return <>{spans(Prism.tokenize(source, grammar))}</>; } catch { return source; }
    }, [source, language]);
});
