import { Pencil } from 'lucide-react';
import { tr, useVeraLocale } from '../services/i18n';
import './messageRewind.css';

export function MessageRewindActions({onChoose}:{onChoose:()=>void}) {
    useVeraLocale();
    return <div className="rewind-actions">
        <button type="button" className="message-edit-button"
            aria-label={tr('Изменить сообщение','Edit message')}
            title={tr('Изменить сообщение и откатить чат и сохранённые правки файлов','Edit message and rewind the chat and tracked file changes')}
            onClick={onChoose}><Pencil size={14}/></button>
    </div>;
}

export function MessageRewindCancel({onCancel,disabled,busy}:{onCancel:()=>void;disabled:boolean;busy:boolean}) {
    useVeraLocale();
    return <button type="button" className="rewind-cancel-button" onClick={onCancel} disabled={disabled}
        title={tr('Вернуть сообщения и отменить откат файлов','Restore the conversation and undo the file rewind')}
        aria-label={tr('Отменить откат','Cancel rewind')}>{busy?tr('Отменяем…','Cancelling…'):tr('Отменить','Cancel')}</button>;
}
