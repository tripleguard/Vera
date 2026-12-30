import { memo, useState } from 'react';
import { ChevronRight, Terminal, Wrench } from 'lucide-react';
import { tr, useVeraLocale } from '../services/i18n';
import type { ToolStep } from '../services/toolActivity';
import './toolActivity.css';

function label(state: string) {
    switch (state) {
        case 'running': return tr('Выполняется', 'Running');
        case 'ok': return tr('Готово', 'Done');
        case 'error': case 'failed': return tr('Ошибка', 'Failed');
        case 'cancelled': return tr('Остановлено', 'Stopped');
        case 'partial': return tr('Частично', 'Partial');
        case 'needs_input': return tr('Нужно уточнение', 'Needs input');
        default: return tr('Результат не получен', 'No result received');
    }
}

function Arguments({ text }: { text: string }) {
    let args: unknown;
    try { args = JSON.parse(text); } catch { /* diagnostic masking or clipping: keep the original safe excerpt */ }
    if (args && typeof args === 'object' && !Array.isArray(args)) {
        const { command, script, ...rest } = args as Record<string, unknown>;
        if (typeof command === 'string' || typeof script === 'string') {
            return <>{typeof command === 'string' && <><dt>{tr('Команда','Command')}</dt><dd><pre>{command}</pre></dd></>}
                {typeof script === 'string' && <><dt>{tr('Скрипт','Script')}</dt><dd><pre>{script}</pre></dd></>}
                {Object.keys(rest).length > 0 && <><dt>{tr('Аргументы','Arguments')}</dt><dd><pre>{JSON.stringify(rest, null, 2)}</pre></dd></>}</>;
        }
    }
    return <><dt>{tr('Аргументы','Arguments')}</dt><dd><pre>{text}</pre></dd></>;
}

function ToolCard({ step, fallback }: { step: ToolStep; fallback: string }) {
    const [open, setOpen] = useState(false);
    const shell = ['shell','bash','powershell','project_terminal','run_code'].includes(step.name);
    const state = step.outcome ?? fallback;
    return <details className="vera-tool-step" data-outcome={state} onToggle={e => setOpen(e.currentTarget.open)}>
        <summary><ChevronRight size={13} className="vera-tool-chevron" aria-hidden="true"/>
            {shell ? <Terminal size={14} aria-hidden="true"/> : <Wrench size={13} aria-hidden="true"/>}
            <code>{step.name}</code><span className="vera-tool-outcome">{label(state)}</span></summary>
        {open && <dl>
            {step.historical ? <dd>{tr('В истории сохранён итог. Команда и вывод не записываются на диск.',
                'History keeps the outcome. The command and output are not saved to disk.')}</dd> :
                <>{step.args && <Arguments text={step.args}/>}
                    <dt>{tr('Вывод','Output')}</dt><dd>{step.result ? <pre>{step.result}</pre> :
                        state === 'running' ? tr('Ожидаю результат…','Waiting for the result…') :
                        tr('Вывод не получен.','No output received.')}</dd></>}
            {step.clipped && <dd>{tr('Показана только часть вывода.','Only part of the output is shown.')}</dd>}
            {step.errorCode && <><dt>{tr('Код ошибки','Error code')}</dt><dd><code>{step.errorCode}</code></dd></>}
        </dl>}
    </details>;
}

export const ToolActivity = memo(function ToolActivity({ steps, fallback = 'unknown' }:
    { steps: ToolStep[]; fallback?: string }) {
    useVeraLocale();
    if (!steps.length) return null;
    return <div className="vera-workspace-message-row vera-tool-activity" role="group"
        aria-label={tr('Действия Веры','Vera’s actions')}>
        {steps.map(s => <ToolCard key={s.key} step={s} fallback={fallback}/>)}
    </div>;
});
