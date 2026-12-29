import { createContext, lazy, memo, Suspense, useContext, useEffect, useRef, useState, type ComponentType, type ReactNode } from 'react';
import ReactMarkdown, { type Components, type ExtraProps } from 'react-markdown';
import { Check, Copy, FolderOpen } from 'lucide-react';
import { fmt, tr, useVeraLocale } from '../services/i18n';
import { remarkSources, remarkTables } from './chatMarkdown';
import './chatMarkdown.css';

const HighlightedCode = lazy(() => import('./HighlightedCode'));
const plugins = [remarkTables, remarkSources];
const rich = createContext<{ source: string; streaming: boolean; showReceipt: boolean; chips: ComponentType<{ sources: string[] }> }>({
    source: '', streaming: false, showReceipt: false, chips: () => null,
});
const supported = new Set('html xml svg markup css javascript js typescript ts json rust rs python py bash shell sh powershell ps1 sql c-like clike'.split(' '));
const aliases: Record<string, string> = { rs: 'rust', ps1: 'powershell', shell: 'bash', sh: 'bash', 'c-like': 'clike' };

function CopyButton({ value, label, content }: { value: string; label: string; content: React.RefObject<HTMLElement> }) {
    const [state, set] = useState<'idle' | 'copied' | 'select'>('idle');
    useEffect(() => {
        if (state === 'idle') return;
        const id = setTimeout(() => set('idle'), 1800);
        return () => clearTimeout(id);
    }, [state]);
    const result = state === 'copied' ? tr('Скопировано', 'Copied') :
        state === 'select' ? tr('Выделено: нажмите Ctrl+C', 'Selected: press Ctrl+C') : '';
    return <><button type="button" className="rich-copy" title={result || label} aria-label={result || label}
        onClick={async () => {
            try { await navigator.clipboard.writeText(value); set('copied'); }
            catch {
                if (!content.current) return;
                const range = document.createRange();
                range.selectNodeContents(content.current);
                const selection = window.getSelection();
                selection?.removeAllRanges(); selection?.addRange(range);
                set('select');
            }
        }}>{state === 'copied' ? <Check size={14} /> : <Copy size={14} />}</button>
        <span className="sr-only" role="status">{result}</span></>;
}

function CodeBlock({ code, language, streaming }: { code: string; language: string; streaming: boolean }) {
    const el = useRef<HTMLElement>(null);
    const id = language.toLowerCase();
    // Incomplete/very large snippets are always readable and copyable; avoid
    // re-tokenizing on every token of an answer or stalling a low-power device.
    const styled = !streaming && code.length <= 16000 && supported.has(id);
    return <div className="rich-code">
        <div className="rich-code-head"><span>{language || tr('Текст', 'Text')}</span>
            <CopyButton content={el} value={code} label={tr('Скопировать код', 'Copy code')} /></div>
        <pre tabIndex={0} aria-label={tr('Блок кода', 'Code block')}><code ref={el}>
            {styled ? <Suspense fallback={code}><HighlightedCode language={aliases[id] || id} source={code} /></Suspense> : code}
        </code></pre>
    </div>;
}

function FencedBlock({ node, children }: React.ComponentProps<'pre'> & ExtraProps) {
    const { streaming } = useContext(rich);
    const child = node?.children[0];
    if (child?.type !== 'element' || child.tagName !== 'code') return <pre>{children}</pre>;
    const classes = child.properties.className;
    const cls = Array.isArray(classes) ? classes.find(c => typeof c === 'string' && c.startsWith('language-')) : '';
    // Only the final renderer-added newline is removed; blank lines and indentation are code.
    const code = child.children.map(c => c.type === 'text' ? c.value : '').join('').replace(/\n$/, '');
    return <CodeBlock code={code} language={typeof cls === 'string' ? cls.slice(9) : ''} streaming={streaming} />;
}

function MarkdownTable({ children, start, end }: { children?: ReactNode; start?: number; end?: number }) {
    const { source } = useContext(rich);
    const table = useRef<HTMLTableElement>(null);
    return <div className="rich-table">
        {start !== undefined && end !== undefined && <div className="rich-table-tools">
            <CopyButton content={table} value={source.slice(start,end)} label={tr('Скопировать таблицу Markdown', 'Copy Markdown table')} /></div>}
        <div className="rich-table-scroll" tabIndex={0} role="region" aria-label={tr('Таблица', 'Table')}>
            <table ref={table}>{children}</table>
        </div>
    </div>;
}
function Citations({ urls, receipt }: { urls: unknown; receipt: unknown }) {
    const { chips: Chips, showReceipt, streaming } = useContext(rich);
    return <>
        {Array.isArray(urls) && <Chips sources={urls.filter((v): v is string => typeof v === 'string')} />}
        {showReceipt && !streaming && typeof receipt === 'string' && <button className="message-file-action" title={receipt}
            onClick={async () => {
                try {
                    if (!window.veraDesktop) throw new Error(tr('Команда доступна в настольной Vera'));
                    await window.veraDesktop.invoke('workspace-reveal-item', receipt);
                } catch (e) { window.alert(fmt('Не удалось открыть папку: {0}', [e instanceof Error ? e.message : String(e)])); }
            }}><FolderOpen size={12} />{tr('Открыть папку с файлом')}</button>}
    </>;
}
const components: Components = {
    pre: FencedBlock,
    code: ({ children }) => <code className="vera-inline-code">{children}</code>,
    table: ({ node, children }) => <MarkdownTable start={node?.position?.start.offset} end={node?.position?.end.offset}>{children}</MarkdownTable>,
    th: ({ children, align, style }) => <th scope="col" style={style ?? { textAlign: align === 'left' || align === 'center' || align === 'right' ? align : undefined }}>{children}</th>,
    footer: ({ node }) => <Citations urls={node?.properties.dataVeraSources} receipt={node?.properties.dataVeraReceipt} />,
    // A model reply must not silently fetch remote images. Real attachments use
    // Vera's separate, user-initiated attachment pipeline.
    img: ({alt}) => <span>{alt}</span>,
    a: ({href, children}) => /^https?:\/\//i.test(href ?? '') ? <a href={href} className="message-link"
        onClick={e => { if (window.veraDesktop) { e.preventDefault(); void window.veraDesktop.openExternal(href!); } }}
        rel="noreferrer noopener">{children}</a> : <>{children}</>,
};

export const AssistantMessageText = memo(function AssistantMessageText({ text, isLightMode, streaming, chips, showReceipt }:
    { text: string; isLightMode: boolean; streaming?: boolean; showReceipt: boolean; chips: ComponentType<{sources: string[]}> }) {
    useVeraLocale();
    return <rich.Provider value={{ source: text, streaming: !!streaming, chips, showReceipt }}>
        <div className={'vera-rich-text ' + (isLightMode ? 'rich-light' : 'rich-dark')}>
            <ReactMarkdown remarkPlugins={plugins} components={components} skipHtml>{text}</ReactMarkdown>
        </div></rich.Provider>;
});
