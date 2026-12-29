import ReactDOM from 'react-dom/client'
import { useVeraLocale, tr, syncVeraLocale } from './services/i18n'
import type { ComponentType } from 'react'

function LocalizedRoute({ View }: { View: ComponentType }) {
    useVeraLocale()
    return <View />
}
import { initDesktop } from './services/desktop'
import './index.css'
import './services/interfacePreferences'

const root = ReactDOM.createRoot(document.getElementById('root')!)

async function renderRoute() {
    const widget = window.location.hash.startsWith('#/widget')
    document.documentElement.classList.toggle('vera-chat-root', !widget)
    const { default: View } = widget ? await import('./components/WidgetView') : await import('./App')
    if (widget === window.location.hash.startsWith('#/widget')) root.render(<LocalizedRoute View={View} />)
}

async function start() {
    await initDesktop()
    window.addEventListener('hashchange', () => { void renderRoute().catch(reportError) })
    await renderRoute()
    void syncVeraLocale()
}

function reportError(error: unknown) {
    console.error('Vera desktop initialization failed', error)
    root.render(<p role="alert">{tr('Не удалось запустить интерфейс Vera.', 'Vera could not start its interface.')}</p>)
}

void start().catch(reportError)
