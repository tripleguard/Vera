import type {} from 'remark-parse';
import type { Plugin } from 'unified';
import type { Root, RootContent, Parent, Paragraph, PhrasingContent } from 'mdast';
import { gfmTable } from 'micromark-extension-gfm-table';
import { gfmTableFromMarkdown } from 'mdast-util-gfm-table';

// Enable only the GFM table extension. No autolinks, task-list controls, raw HTML,
// remote plugins or Markdown serialization are needed to display a reply.
export const remarkTables: Plugin<[], Root> = function () {
    const data = this.data();
    (data.micromarkExtensions ??= []).push(gfmTable());
    (data.fromMarkdownExtensions ??= []).push(gfmTableFromMarkdown());
};

function webAddress(value: string) {
    try {
        const url = new URL(value);
        return (url.protocol === 'https:' || url.protocol === 'http:') && !!url.hostname;
    } catch { return false; }
}

// The tool protocol sometimes appends "(sources: …)" or bare URLs. Extract
// them only from prose after parsing: URLs, empty lines and indentation in code,
// formatted Markdown links, table cells and inline literals must remain intact.
export const remarkSources: Plugin<[], Root> = () => tree => {
    const sources = new Set<string>();
    // Legacy producers supplied a plain receipt instead of attachment metadata.
    // Only top-level prose qualifies, never quoted/example code, links or cells.
    let receipt: string | null = null;
    for (const n of tree.children) {
        if (n.type === 'paragraph' && n.children.length === 1 && n.children[0].type === 'text') {
            receipt = fileReceipt(n.children[0].value);
            if (receipt) break;
        }
    }
    const take = (raw: string) => {
        if (!webAddress(raw)) return raw;
        sources.add(raw);
        return '';
    };
    const bare = /https?:\/\/[^\s,)<>"\]]+/gi;
    const prose = (p: Paragraph) => {
        const visit = (item: PhrasingContent) => {
            if (item.type === 'text') {
                item.value = item.value.replace(/[ \t]*\((?:источники?|sources?):[ \t]*([^)\r\n]+)\)/gi, (whole, list: string) => {
                    const urls = list.match(bare);
                    if (!urls?.length || !urls.every(webAddress)) return whole;
                    urls.forEach(url => sources.add(url));
                    return '';
                }).replace(bare, take);
            } else if (item.type === 'emphasis' || item.type === 'strong') {
                item.children.forEach(visit);
            }
        };
        p.children.forEach(visit);
    };
    const walk = (parent: Parent) => {
        for (const n of parent.children as RootContent[]) {
            if (n.type === 'paragraph') prose(n);
            else if (n.type === 'list' || n.type === 'listItem' || n.type === 'blockquote') walk(n);
        }
    };
    walk(tree);
    if (sources.size || receipt) tree.children.push({
        type: 'paragraph',
        data: { hName: 'footer', hProperties: { dataVeraSources: [...sources], dataVeraReceipt: receipt } },
        children: [],
    });
};

function fileReceipt(text: string): string | null {
    return /^(?:Файл создан|Презентация создана|Документ сохран[её]н|Markdown создан|Документ Word создан|Excel таблица создана):\s*([A-Z]:\\[^\r\n]+?\.(?:pptx|docx|xlsx|pdf|txt|md|csv|json|py))(?=\s|$)/im.exec(text)?.[1] ?? null;
}
