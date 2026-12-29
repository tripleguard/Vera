import { useState, type MouseEvent } from 'react';
import { Check, Copy } from 'lucide-react';
import { version } from '../../package.json';
import { useVeraLocale } from '../services/i18n';
import { PreferenceGroup, PreferenceRow } from './PreferenceRows';
import './AboutSettings.css';

const repository = 'https://github.com/tripleguard/Vera';
type Release = { tag: string; relation: 'ahead' | 'current' | 'newer' };
type Runtime = { label: string; busy: boolean; open: () => void };

export function AboutSettings({ runtime }: { runtime?: Runtime }) {
    const { locale, t } = useVeraLocale();
    const [release, setRelease] = useState<Release | null>(null);
    const [checked, setChecked] = useState<number>();
    const [state, setState] = useState<'idle' | 'checking' | 'done' | 'error'>('idle');
    const [copied, setCopied] = useState<'idle' | 'ok' | 'error'>('idle');
    const [linkError, setLinkError] = useState(false);

    async function check() {
        if (state === 'checking') return;
        setState('checking');
        try {
            const result = await window.veraDesktop?.invoke<Release>('check-vera-release');
            if (!result || !['ahead','current','newer'].includes(result.relation)) throw Error();
            setRelease(result); setState('done');
        } catch { setState('error'); }
        setChecked(Date.now());
    }
    function external(url: string, label: string) {
        const open = async (e: MouseEvent<HTMLAnchorElement>) => {
            if (!window.veraDesktop) return;
            e.preventDefault(); setLinkError(false);
            try { await window.veraDesktop.openExternal(url); } catch { setLinkError(true); }
        };
        return <a className="settings-action-button" href={url} target="_blank" rel="noopener noreferrer" onClick={open}>{label}</a>;
    }
    const status = state === 'error' ? t('Не удалось проверить релиз. Попробуйте позже.', 'Could not check the release. Try again later.')
        : state === 'checking' ? t('Проверяю GitHub…', 'Checking GitHub…')
        : !release ? t('Обновления Vera', 'Vera updates')
        : release.relation === 'newer' ? t('Доступна Vera ', 'Vera update available: ') + release.tag
        : release.relation === 'ahead' ? t('Эта сборка новее опубликованной ', 'This build is ahead of the published ') + release.tag
        : t('Установлена последняя версия · ', 'You have the latest version · ') + release.tag;
    const when = checked ? new Intl.DateTimeFormat(locale, { dateStyle:'short', timeStyle:'short' }).format(checked) : '';
    return <div className="about-settings">
        <PreferenceGroup title="Vera" id="settings-about-version">
            <PreferenceRow label={t('Версия приложения', 'Application version')}>
                <span className="about-version">{version}</span>
                <button className="about-copy" type="button" aria-label={t('Скопировать версию', 'Copy version')}
                    title={t('Скопировать версию', 'Copy version')} data-about-copy onClick={async () => {
                        try { await navigator.clipboard.writeText(version); setCopied('ok'); }
                        catch { setCopied('error'); }
                    }}>{copied === 'ok' ? <Check size={14}/> : <Copy size={14}/>}</button>
                <span role="status" className={copied === 'error' ? 'about-subtle' : 'sr-only'}>{copied === 'ok' ? t('Версия скопирована', 'Version copied')
                    : copied === 'error' ? t('Не скопировано', 'Copy failed') : ''}</span>
            </PreferenceRow>
            <div aria-live="polite" data-about-release={state}>
                <PreferenceRow label={status} description={checked
                    ? t('Последняя проверка: ', 'Last checked: ') + when
                    : t('Проверка на GitHub только по нажатию.', 'GitHub is checked only when you ask.')}>
                    <button className="settings-action-button" type="button" disabled={state === 'checking'} data-about-check onClick={check}>
                        {state === 'checking' ? t('Проверяю…', 'Checking…') : t('Проверить', 'Check now')}</button>
                </PreferenceRow>
            </div>
            {version === '1.1.3' && <details className="about-changes">
                <summary>{t('Что нового в этой сборке', 'What’s new in this build')}</summary>
                <ul>
                    <li>{t('В чате появились таблицы и блоки кода с подсветкой.', 'Chat responses can show tables and syntax-highlighted code.')}</li>
                    <li>{t('Документы Word и книги Excel открываются в панели проекта.', 'Preview Word documents and Excel workbooks in the project panel.')}</li>
                    <li>{t('Инспектор контекста показывает, какие сообщения и правила получила модель.', 'The context inspector shows the messages and instructions sent to the model.')}</li>
                </ul>
            </details>}
            <PreferenceRow label={t('Опубликованные версии', 'Published releases')}>
                {external(repository + '/releases/latest', t('Примечания к релизу', 'Release notes'))}
            </PreferenceRow>
        </PreferenceGroup>
        <PreferenceGroup title={t('Помощь', 'Help')} id="settings-about-help">
            <PreferenceRow label={t('Руководство пользователя', 'User guide')}>
                {external(locale === 'en' ? 'https://docs.agentvera.ru/en.html' : 'https://docs.agentvera.ru/', t('Документация', 'Documentation'))}
            </PreferenceRow>
            <PreferenceRow label={t('Сообщить о проблеме', 'Report a problem')}>
                {external(repository + '/issues', 'GitHub Issues')}
            </PreferenceRow>
        </PreferenceGroup>
        <details className="about-details settings-page-section" id="settings-about-details">
            <summary>{t('Дополнительно', 'More information')}</summary>
            <div className="settings-page-card">
                {runtime && <PreferenceRow label={t('Движок модели', 'Model runtime')} description="llama.cpp">
                    <button className="settings-action-button" type="button" disabled={runtime.busy} onClick={runtime.open} data-about-runtime>{runtime.label}</button>
                </PreferenceRow>}
                <PreferenceRow label={t('Сайт Vera', 'Vera website')}>
                    {external(locale === 'en' ? 'https://agentvera.ru/en/' : 'https://agentvera.ru/', 'agentvera.ru')}
                </PreferenceRow>
                <PreferenceRow label={t('Исходный код', 'Source code')}>{external(repository, 'GitHub')}</PreferenceRow>
                <PreferenceRow label={t('Лицензия приложения', 'Application license')}>{external(repository + '/blob/main/LICENSE', 'MIT')}</PreferenceRow>
            </div>
        </details>
        <p className="about-credit">{t('Автор: ', 'Author: ')}TripleGuard</p>
        {linkError && <p role="alert" className="about-subtle">{t('Не удалось открыть ссылку.', 'Could not open the link.')}</p>}
    </div>;
}
