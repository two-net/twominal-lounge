import { mount } from 'svelte'
import App from './App.svelte'

// Phones and tablets have a page of their own, see `index.html`. They must not even connect, or
// that would end the visit of the user on their computer (ACC-7).
const needsComputer = document.querySelector<HTMLElement>('#needs-computer')!
if (needsComputer.hidden) mount(App, { target: document.body })
