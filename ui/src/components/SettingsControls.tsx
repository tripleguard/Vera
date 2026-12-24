import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronDown } from 'lucide-react';
import { tr } from '../services/i18n';
import './SettingsControls.css';

export type SettingsOption = {
    value: string;
    label: string;
    description?: string;
    disabled?: boolean;
};

type SelectProps = {
    id?: string;
    ariaLabel: string;
    value: string;
    options: readonly SettingsOption[];
    onChange: (value: string) => void;
    disabled?: boolean;
    placeholder?: string;
    className?: string;
    ariaDescribedBy?: string;
    invalid?: boolean;
};

// Select-only ARIA combobox. Keep focus on the trigger so the modal's focus
// trap doesn't accidentally tab through every option. The popup lives at the
// dialog level, outside the scrolling settings pane, and stays within the viewport.
export function SettingsSelect({
    id, ariaLabel, value, options, onChange, disabled = false, placeholder,
    className = '', ariaDescribedBy, invalid,
}: SelectProps) {
    const listId = useId();
    const [open, setOpen] = useState(false);
    const [active, setActive] = useState(-1);
    const [position, setPosition] = useState<CSSProperties | null>(null);
    const trigger = useRef<HTMLButtonElement>(null);
    const popup = useRef<HTMLDivElement>(null);
    const typeAhead = useRef({ text: '', last: 0 });
    const enabled = options.flatMap((option, i) => option.disabled ? [] : [i]);
    const unavailable = disabled || !enabled.length;
    const selected = options.find(option => option.value === value);
    const selectedIndex = options.findIndex(option => option.value === value && !option.disabled);
    const visibleMenu = open && !unavailable;
    const host = trigger.current?.closest('.vera-settings') || document.body;

    function close() {
        setOpen(false);
        setPosition(null);
        typeAhead.current = { text: '', last: 0 };
    }

    function show(index = selectedIndex !== -1 ? selectedIndex : enabled[0] ?? -1) {
        if (unavailable) return;
        setActive(index);
        setOpen(true);
    }

    function choose(index: number) {
        const option = options[index];
        if (!option || option.disabled || disabled) return;
        // Don't save when selecting the existing value.
        close();
        trigger.current?.focus({ preventScroll: true });
        if (option.value !== value) onChange(option.value);
    }

    useLayoutEffect(() => {
        if (!visibleMenu || !trigger.current) return;
        const anchor = trigger.current;
        const place = () => {
            const rect = anchor.getBoundingClientRect();
            const parent = anchor.closest('.vera-settings')?.getBoundingClientRect();
            const viewportW = document.documentElement.clientWidth;
            const viewportH = document.documentElement.clientHeight;
            // Keep the popup within its owning dialog, including in compact layouts.
            const gap = 4;
            const safe = 8;
            const bounds = {
                left: Math.max(safe, (parent?.left ?? 0) + safe),
                right: Math.min(viewportW - safe, (parent?.right ?? viewportW) - safe),
                top: Math.max(safe, (parent?.top ?? 0) + safe),
                bottom: Math.min(viewportH - safe, (parent?.bottom ?? viewportH) - safe),
            };
            const width = Math.min(Math.max(rect.width, 286), bounds.right - bounds.left);
            const left = Math.max(bounds.left, Math.min(rect.left, bounds.right - width));
            const below = Math.max(0, bounds.bottom - rect.bottom - gap);
            const above = Math.max(0, rect.top - bounds.top - gap);
            // Scroll within the option list rather than ever obscuring its anchor.
            const flip = below < Math.min(280, above);
            if (rect.height === 0 || width < 100 || rect.bottom <= bounds.top || rect.top >= bounds.bottom
                || rect.right <= bounds.left || rect.left >= bounds.right || Math.max(below, above) < 70) {
                close();
                return;
            }
            const maxHeight = Math.min(288, flip ? above : below);
            setPosition({
                left, width, maxHeight,
                ...(flip ? { bottom: viewportH - rect.top + gap } : { top: rect.bottom + gap }),
            });
        };
        place();
        const resize = new ResizeObserver(place);
        resize.observe(anchor);
        window.addEventListener('resize', place);
        return () => {
            resize.disconnect();
            window.removeEventListener('resize', place);
        };
    }, [visibleMenu]);

    useEffect(() => {
        if (!visibleMenu) return;
        if (!enabled.includes(active)) setActive(enabled[0] ?? -1);
        // Option sets can change after device enumeration, even while the menu is open.
    }, [visibleMenu, options, active]); // eslint-disable-line react-hooks/exhaustive-deps

    useLayoutEffect(() => {
        if (!visibleMenu || !position) return;
        const list = popup.current;
        const option = list?.querySelector<HTMLElement>('[data-option-index="' + active + '"]');
        if (!list || !option) return;
        const row = option.getBoundingClientRect(), panel = list.getBoundingClientRect();
        // Only scroll the popup. scrollIntoView can move the enclosing dialog.
        if (row.top < panel.top + 4) list.scrollTop -= panel.top + 4 - row.top;
        else if (row.bottom > panel.bottom - 4) list.scrollTop += row.bottom - panel.bottom + 4;
    }, [active, visibleMenu, position]);

    useEffect(() => {
        if (!visibleMenu) {
            if (open) close();
            return;
        }
        const outside = (e: PointerEvent) => {
            const target = e.target as Node;
            if (!trigger.current?.contains(target) && !popup.current?.contains(target)) close();
        };
        const escape = (e: globalThis.KeyboardEvent) => {
            if (e.key !== 'Escape') return;
            e.preventDefault();
            e.stopImmediatePropagation();
            close();
            trigger.current?.focus({ preventScroll: true });
        };
        const scroll = (e: Event) => {
            if (!popup.current?.contains(e.target as Node)) close();
        };
        const focus = (e: FocusEvent) => {
            if (e.target !== trigger.current && !popup.current?.contains(e.target as Node)) close();
        };
        document.addEventListener('pointerdown', outside, true);
        document.addEventListener('keydown', escape, true);
        document.addEventListener('scroll', scroll, true);
        document.addEventListener('focusin', focus, true);
        return () => {
            document.removeEventListener('pointerdown', outside, true);
            document.removeEventListener('keydown', escape, true);
            document.removeEventListener('scroll', scroll, true);
            document.removeEventListener('focusin', focus, true);
        };
    }, [visibleMenu, open]);

    function handleKey(e: KeyboardEvent<HTMLButtonElement>) {
        if (unavailable) return;
        if (e.key === 'Tab') {
            if (visibleMenu) close();
            return;
        }
        // Keep Enter/Space from triggering the native click twice.
        const arrows = ['ArrowDown', 'ArrowUp', 'Home', 'End', 'PageUp', 'PageDown'];
        if (arrows.includes(e.key) || e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            if (!visibleMenu) {
                if (e.key === 'Home') show(enabled[0]);
                else if (e.key === 'End') show(enabled[enabled.length - 1]);
                else show();
                return;
            }
            if (e.key === 'Enter' || e.key === ' ') { choose(active); return; }
            let at = enabled.indexOf(active);
            if (e.key === 'Home') at = 0;
            else if (e.key === 'End') at = enabled.length - 1;
            else {
                const step = e.key.startsWith('Page') ? 5 : 1;
                at = Math.max(0, Math.min(enabled.length - 1, at + (e.key.endsWith('Down') ? step : -step)));
            }
            setActive(enabled[at] ?? -1);
            return;
        }
        if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {
            const now = performance.now(), prior = typeAhead.current;
            const char = e.key.toLocaleLowerCase();
            const text = now - prior.last < 650 ? prior.text + char : char;
            typeAhead.current = { text, last: now };
            const current = visibleMenu ? active : selectedIndex;
            const start = enabled.indexOf(current) + 1;
            const ordered = [...enabled.slice(start), ...enabled.slice(0, start)];
            const index = ordered.find(i => options[i].label.toLocaleLowerCase().startsWith(text))
                ?? ordered.find(i => options[i].label.toLocaleLowerCase().startsWith(char));
            if (index !== undefined) {
                e.preventDefault();
                if (visibleMenu) setActive(index); else show(index);
            }
        }
    }

    return (
        <div className={'settings-control-select settings-choice-menu ' + className}>
            <button type="button" ref={trigger} id={id} role="combobox"
                    className="settings-control-trigger audio-device-trigger"
                    data-value={value}
                    aria-label={ariaLabel}
                    aria-haspopup="listbox"
                    aria-expanded={visibleMenu}
                    aria-controls={visibleMenu ? listId : undefined}
                    aria-activedescendant={visibleMenu && active >= 0 ? listId + '-' + active : undefined}
                    aria-describedby={ariaDescribedBy}
                    aria-invalid={invalid || undefined}
                    title={selected?.label || undefined}
                    disabled={unavailable}
                    onKeyDown={handleKey}
                    onClick={() => visibleMenu ? close() : show()}>
                <span className="settings-control-copy">
                    <span className="settings-control-label">{selected?.label ?? placeholder ?? (value || tr('Выберите', 'Choose'))}</span>
                </span>
                <ChevronDown className="settings-control-chevron" size={14} strokeWidth={1.8} aria-hidden="true" />
            </button>
            {visibleMenu && position && createPortal(
                <div ref={popup} id={listId} role="listbox" aria-label={ariaLabel}
                     className="settings-control-popup audio-device-options"
                     style={position}>
                    {options.map((option, index) => (
                        <div key={option.value} id={listId + '-' + index}
                             data-option-index={index} data-value={option.value}
                             className={'settings-control-option' + (value === option.value ? ' selected' : '') + (active === index ? ' highlighted' : '')}
                             role="option" aria-selected={value === option.value}
                             aria-disabled={option.disabled || undefined}
                             onPointerMove={event => {
                                 if (event.pointerType === 'mouse' && !option.disabled) setActive(index);
                             }}
                             onPointerDown={event => {
                                 if (event.pointerType === 'mouse') event.preventDefault();
                             }}
                             onClick={() => choose(index)}>
                            <span className="settings-control-copy">
                                <span className="settings-control-label">{option.label}</span>
                                {option.description && <span className="settings-control-detail">{option.description}</span>}
                            </span>
                            {value === option.value && <Check size={15} strokeWidth={2} className="settings-control-check" aria-hidden="true" />}
                        </div>
                    ))}
                </div>, host
            )}
        </div>
    );
}

export function SettingsSwitch({
    checked, disabled, onChange, label, description, id, className = '', compact = false,
}: {
    checked: boolean;
    disabled?: boolean;
    onChange: (checked: boolean) => void;
    label: string;
    description?: string;
    id?: string;
    className?: string;
    compact?: boolean;
}) {
    const descriptionId = useId();
    return (
        <button type="button" id={id} role="switch" aria-checked={checked} aria-label={label}
                aria-describedby={description && !compact ? descriptionId : undefined}
                title={compact ? label : undefined}
                disabled={disabled}
                className={'settings-control-switch settings-toggle-row ' + (compact ? 'compact ' : '') + className}
                onClick={() => onChange(!checked)}>
            {!compact && <span className="settings-toggle-copy">
                <strong>{label}</strong>
                {description && <span id={descriptionId}>{description}</span>}
            </span>}
            <span className="settings-control-track" aria-hidden="true"><span className="settings-control-thumb" /></span>
        </button>
    );
}
