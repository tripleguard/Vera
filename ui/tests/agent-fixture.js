// Only renderer tests replace the agent. Native windows, files and browser use real IPC.
const agent = window.testAgent = {
    watches: 0,
    actions: [],
    status: { type: 'agent_status', ready: true, mode: 'text_only' },
    profile: {
        config: () => ({ model: {}, audio: {}, tts: {}, ui: {} }),
        prompt: () => ({ content: '', default_content: '', max_chars: 16000, is_custom: false }),
        skills: () => ({ skills: [] }),
        heartbeat: () => [],
        memory: () => ({ profile: {}, facts: [], categories: [] }),
        image_options: () => ({ mode: 'auto' }),
    },
    session: () => ({ sessions: [], messages: [], has_more: false }),
    emit(data) { this.output.onmessage({ type: 'event', data }); },
    reconnect() { this.output.onmessage({ type: 'reconnect' }); },
};
const nativeFetch = window.fetch.bind(window);
window.fetch = async (input, options) => {
    const url = new URL(input instanceof Request ? input.url : input, location.href);
    if (url.hostname !== 'ipc.localhost') return nativeFetch(input, options);
    const command = decodeURIComponent(url.pathname.slice(1));
    if (command === 'plugin:event|listen') {
        const {event, handler} = JSON.parse(options.body);
        if (event === 'widget-state') agent.widget = payload => window.__TAURI_INTERNALS__.runCallback(handler, { event, payload });
        if (event === 'widget-reaction') agent.widgetReaction = payload => window.__TAURI_INTERNALS__.runCallback(handler, { event, payload });
    }
    if (!command.startsWith('agent_')) return nativeFetch(input, options);
    try {
        const args = command === 'agent_upload' ? options.body : JSON.parse(options.body);
        const result = await dispatchAgent(command, args, options);
        return Response.json(result ?? null, { headers: { 'Tauri-Response': 'ok' } });
    } catch (error) {
        return Response.json(String(error), { headers: { 'Tauri-Response': 'error' } });
    }
};
async function dispatchAgent(command, args, options) {
    const action = args?.action;
    switch (command) {
        case 'agent_watch':
            agent.watches++;
            let index = 0;
            const channel = Number(args.output.split(':').pop());
            agent.output = { onmessage: message => window.__TAURI_INTERNALS__.runCallback(channel, { index: index++, message }) };
            agent.output.onmessage({ type: 'snapshot', data: agent.status ? [agent.status] : [] });
            return;
        case 'agent_unwatch':
            return;
        case 'agent_profile':
            return agent.profile[action.type](action);
        case 'agent_session':
            return agent.session(action);
        case 'agent_upload':
            return agent.upload(args, new Headers(options.headers));
        case 'agent_task':
            agent.actions.push(action);
            if (action.type === 'voice_inspect') return { inputs: [], outputs: [] };
            return {};
        default: throw new Error('Unexpected agent command ' + command);
    }
}
