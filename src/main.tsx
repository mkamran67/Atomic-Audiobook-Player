import { StrictMode } from 'react'
import { Provider } from 'react-redux'
import './i18n'
import { createRoot } from 'react-dom/client'
import '@fontsource/inter/300.css'
import '@fontsource/inter/400.css'
import '@fontsource/inter/500.css'
import '@fontsource/inter/600.css'
import '@fontsource/inter/700.css'
import 'remixicon/fonts/remixicon.css'
import './index.css'
import App from './App'
import { store } from './store'
import { loadPrefs, getPref } from './api/prefs'
import { applyTheme } from './utils/theme'

// Settings come from the backend before the first render, so the theme and
// font size don't flash and every component can read them synchronously.
await loadPrefs()
applyTheme(getPref('theme') ?? 'system')

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <Provider store={store}>
      <App />
    </Provider>
  </StrictMode>,
)
