import './app.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { installRouter } from './lib/router.svelte';

installRouter();

const app = mount(App, {
  target: document.getElementById('app') as HTMLElement
});

export default app;
