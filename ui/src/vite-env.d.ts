/// <reference types="vite/client" />

type VeraDesktopListener = (event: unknown, ...args: any[]) => void;

interface VeraDesktopApi {
    send(channel: string, ...args: any[]): void;
    invoke<T = unknown>(channel: string, ...args: any[]): Promise<T>;
    on(channel: string, listener: VeraDesktopListener): void;
    removeListener(channel: string, listener: VeraDesktopListener): void;
    openExternal(url: string): Promise<void>;
    startTerminal(size: { cols: number; rows: number }, callback: (event: VeraTerminalEvent) => void): Promise<void>;
}

type VeraTerminalEvent = { type: 'cleared'; value: boolean } | { type: 'output'; value: string } | { type: 'exit'; value: number };

interface Window {
    veraDesktop?: VeraDesktopApi;
}
