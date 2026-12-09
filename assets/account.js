(() => {
  if (location.hostname !== 'www.tixr.com' || document.readyState === 'loading') return 'loading';
  const visible = element => element.getClientRects().length && getComputedStyle(element).visibility !== 'hidden';
  const shown = selector => [...document.querySelectorAll(selector)].some(visible);
  if (shown('iframe[src*="captcha"],iframe[src*="datadome"]')) return 'challenge';
  if (/^\/(login|sign-in)(\/|$)/i.test(location.pathname)) return 'signed_out';
  if (location.pathname === '/home/profile') {
    if (shown('[action=logout]') || (shown('[action=editEmail]') && shown('[action=editPassword]'))) return 'signed_in';
  }
  if (shown('[action=login],input[autocomplete="current-password"]') && !shown('[action=editPassword]')) return 'signed_out';
  return 'loading';
})()
