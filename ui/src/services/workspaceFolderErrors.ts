import { tr } from './i18n';

export function workspaceFolderError(code: string) {
    if (code === 'folder_unc_cmd') return tr('Для CMD выберите папку на диске с буквой. Сетевой путь без буквы диска CMD не поддерживает.', 'Choose a folder on a drive with a letter for CMD. CMD does not support UNC working directories.');
    if (code === 'folder_denied') return tr('Нет доступа к этой папке.', 'You don’t have permission to open this folder.');
    if (code === 'folder_missing') return tr('Папка не найдена. Возможно, её переместили.', 'Folder not found. It may have been moved.');
    if (code === 'folder_invalid') return tr('Введите полный путь к папке Windows.', 'Enter a full Windows folder path.');
    return tr('Не удалось открыть папку. Проверьте путь и доступ к диску.', 'Couldn’t open this folder. Check the path and drive.');
}
