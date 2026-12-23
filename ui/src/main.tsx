import ReactDOM from 'react-dom/client'
import { initDesktop } from './services/desktop'
import './index.css'

const root = ReactDOM.createRoot(document.getElementById('root')!)

async function renderRoute() {
    const widget = window.location.hash.startsWith('#/widget')
    document.documentElement.classList.toggle('vera-chat-root', !widget)
    const { default: View } = widget ? await import('./components/WidgetView') : await import('./App')
    if (widget === window.location.hash.startsWith('#/widget')) root.render(<View />)
}

async function start() {
    await initDesktop()
    window.addEventListener('hashchange', () => { void renderRoute().catch(reportError) })
    await renderRoute()
}

function reportError(error: unknown) {
    console.error('Vera desktop initialization failed', error)
    root.render(<p role="alert">Не удалось запустить интерфейс Vera.</p>)
}

void start().catch(reportError)
