import { useBridge } from './store';

/*
 * Settings is a full surface that hides the control that opened it, so focus has to be handed in
 * and back out by hand. The store subscription runs synchronously inside `setState`, before React
 * re-renders, so `document.activeElement` is still the invoking control (button, menu item or the
 * field that had focus for Ctrl+,). It is imported by App, so it is live before Settings
 * lazy-loads for the first time.
 */
let opener: HTMLElement | null = null;

useBridge.subscribe((state, prev) => {
  if (state.settings && !prev.settings) {
    let active = document.activeElement;
    // A menu item unmounts with its menu: remember the menu's trigger instead.
    const menu = active?.closest('[role="menu"]');
    if (menu?.id) active = document.querySelector(`[aria-controls="${CSS.escape(menu.id)}"]`);
    opener = active instanceof HTMLElement && active !== document.body ? active : null;
    // Settings is about to hide the focused control. Hiding it fires no blur event, so a tooltip
    // it opened on focus would stay open and swallow the next Esc; blur it explicitly first.
    const focused = document.activeElement;
    if (focused instanceof HTMLElement) focused.blur();
  }
});

function usable(el: Element | null | undefined): el is HTMLElement {
  return (
    el instanceof HTMLElement &&
    el.isConnected &&
    el.getClientRects().length > 0 &&
    !el.closest('[inert], [aria-hidden="true"], .settings-page')
  );
}

/**
 * After Settings closes, focus the control that opened it. Falls back to the app sidebar's Settings
 * button, then the chat header (phones, where the sidebar is closed).
 */
export function restoreSettingsFocus() {
  const target = [
    opener,
    document.querySelector('[data-settings-trigger]'),
    document.querySelector('.chat-header button'),
  ].find(usable);
  opener = null;
  target?.focus();
}

/**
 * For menus and dialogs that can open Settings: pass as `onCloseAutoFocus`. When the overlay closed
 * because Settings opened, it must not pull focus back to its (now hidden) trigger or <body> after
 * Settings has focused its heading.
 */
export function keepSettingsFocus(event: Event) {
  if (useBridge.getState().settings) event.preventDefault();
}
