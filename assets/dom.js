(() => {
  const finalRe = /^\s*(pay\b|place (your )?order|complete (my |your )?(purchase|order)|purchase\b|confirm (and )?(pay|purchase|order)|submit (order|payment)|buy now)/i;
  const advanceRe = /^\s*(continue|next|proceed|check ?out|add to cart(?:\s*(&|and)\s*proceed)?|i agree.{0,6}check ?out|save (and|&) continue|go to check ?out|review order)/i;
  const visible = e => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const enabled = e => !e.disabled && !e.hasAttribute('disabled') && e.getAttribute('aria-disabled') !== 'true';
  const text = e => (e.innerText || e.getAttribute('aria-label') || e.value || '').trim();
  const clickable = re => [...document.querySelectorAll('button,a,[role=button],input[type=submit]')].find(e => visible(e) && enabled(e) && re.test(text(e)) && !/purchase policy|payment methods/i.test(text(e)));
  const finalButton = () => clickable(finalRe) || [...document.querySelectorAll('[action=submit]')].find(e=>visible(e)&&enabled(e)&&e.querySelector('.submit-order-label'));
  const leavesFor = re => [...document.querySelectorAll('.name,button,a,[role=button],h1,h2,h3,label,span,div,p')].filter(e => visible(e) && !e.children.length && (e.textContent||'').length < 180 && re.test(e.textContent||'')).sort((a,b)=>Number(b.classList.contains('name'))-Number(a.classList.contains('name')));
  const declineLabel = /^(?:no[,\s]+thanks|no[,\s]+thank you|skip(?: (?:the |these |all )?(?:add[ -]?ons?|extras))?|skip to (?:cart|checkout)|continue without (?:add[ -]?ons?|extras)|not now|maybe later)[.!]?$/i;
  const offerWords = /\b(add[ -]?ons?|optional (?:extras|items)|merchandise|booster box|playmat|enhance your (?:order|experience))\b/i;
  const purchaseOffer = /^add to cart (?:&|and) (?:proceed|continue)/i;
  function addonOffer() {
    const dialogs = [...document.querySelectorAll('dialog[open],[role=dialog],[aria-modal=true],.modal')].filter(visible);
    const root = dialogs.at(-1) || document.body;
    if (!root) return null;
    const controls = [...root.querySelectorAll('button,a,[role=button],input[type=button],input[type=submit]')].filter(visible);
    const decline = controls.find(e => declineLabel.test(text(e).replace(/\s+/g, ' ')));
    const add = controls.find(e => purchaseOffer.test(text(e)));
    const heading = root.querySelector('h1,h2,h3,[role=heading],.modal-title');
    if (dialogs.length && ((decline && offerWords.test(text(root))) || add || (heading && /^(optional )?add[ -]?ons?$/i.test(text(heading))))) return {root, decline};
    if (!decline) return add && offerWords.test(text(root)) ? {root, decline} : null;
    for (let scope = decline.parentElement; scope; scope = scope.parentElement) {
      if ((add && scope.contains(add)) || (text(scope).length < 2500 && offerWords.test(text(scope)))) return {root:scope.closest("dialog,[role=dialog],section,form,main") || root, decline};
      if (scope === root) break;
    }
    return null;
  }
  function state() {
    const body = document.body?.innerText || '';
    if (/captcha-delivery\.com|datadome/i.test(location.href) || [...document.querySelectorAll('iframe')].some(f => visible(f) && /captcha-delivery\.com|datadome/i.test(f.src)) || (body.length < 1200 && /verify you are (a )?human|are you a robot|press (&|and) hold|slide to complete/i.test(body))) return 'captcha';
    if (/waiting room|you[’']?re (now )?in line|you are (now )?in line|estimated wait|do not refresh|don[’']?t refresh/i.test(body)) return 'queue';
    if (addonOffer()) return 'addon';
    if (finalButton()) return 'final';
    return 'other';
  }
  function experience(pattern) {
    const re = new RegExp(pattern, 'i');
    const leaf = leavesFor(re).find(e=>!e.closest('.text-content'));
    if (!leaf) return {found:false};
    let soon = false, current = leaf;
    for (let i=0; i<5 && current; i++, current=current.parentElement) {
      const value = text(current);
      if (i > 0 && (/side events/i.test(value) || value.length > 400)) break;
      if (/available soon|coming soon|not yet on sale|on sale (soon|at)/i.test(value)) soon=true;
    }
    return {found:true, soon};
  }
  function snapshot(args) {
    return {state:state(), url:location.href, title:document.title, confirmed:/your order is confirmed/i.test(document.body?.innerText || ''), experience:experience(args.experience_card), badge:experience('^(?:'+args.badge+')'), side_events:/side events/i.test(document.body?.innerText || ''), login:clickable(/^\s*(log ?in|sign ?in)\s*$/i) ? '로그인 필요' : '로그인 추정 (화면 확인 필요)'};
  }
  function setValue(e, value) {
    const proto = e instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : e instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, value);
    e.dispatchEvent(new Event('input', {bubbles:true}));
    e.dispatchEvent(new Event('change', {bubbles:true}));
  }
  function fill(att) {
    const values={...att, full_name:[att.first_name,att.last_name].filter(Boolean).join(' ')};
    const mapping=[['play_riftbound_email',/play ?riftbound|riftbound.*e-?mail/i],['riot_id',/riot ?(id|account|name)|game name|riot/i],['first_name',/first ?name|given name/i],['last_name',/last ?name|surname|family name/i],['full_name',/(full|will ?call|attendee|badge|ticket ?holder).{0,12}name|^\s*name\s*\*?$/i],['email',/e-?mail/i],['phone',/phone|mobile/i]];
    let changed=false;
    for (const e of document.querySelectorAll('input,textarea')) {
      if (!visible(e) || !enabled(e) || e.readOnly || !['text','email','tel','textarea',''].includes(e.type)) continue;
      const label=[...(e.labels || [])].map(l=>l.innerText).join(' ')+' '+(e.getAttribute('aria-label')||'')+' '+(e.placeholder||'');
      if (/card|credit|password|security code|cvv|cvc|otp/i.test(label)) continue;
      const entry=mapping.find(([,re])=>re.test(label));
      if (entry && values[entry[0]] && e.value!==String(values[entry[0]])) { setValue(e,values[entry[0]]); changed=true; }
    }
    return changed;
  }
  function selectItem({pattern,others,qty}) {
    const re=new RegExp('^(?:'+pattern+')','i');
    const leaves=leavesFor(re).filter(e=>!e.closest('.text-content'));
    for (const leaf of leaves.slice(0,6)) {
      let container=leaf.parentElement;
      for(let level=0;level<7 && container;level++,container=container.parentElement) {
        const controls=[...container.querySelectorAll('select,input[type=number],input[type=checkbox],input[type=radio],button,[role=button],a[action=add]')].filter(e=>visible(e)&&enabled(e));
        if (!controls.length) continue;
        // A prerequisite note can mention Standard Admission inside the Main/Premium card.
        if (others.some(p=>[...container.querySelectorAll('.name,h2,h3,label')].some(e=>e!==leaf && new RegExp('^(?:'+p+')','i').test(text(e))))) break;
        const quantity=controls.find(e=>e.matches('select,input[type=number]'));
        if(quantity) {
          if(quantity.tagName==='SELECT' && ![...quantity.options].some(o=>o.value===String(qty) && !o.disabled)) continue;
          setValue(quantity,String(qty)); return true;
        }
        const choice=controls.find(e=>e.matches('input[type=checkbox],input[type=radio]'));
        if(choice) { if(!choice.checked) choice.click(); return choice.checked; }
        const plus=controls.find(e=>/^(\+|add|plus|increase|increment|select|choose|get)\b|^\+$/.test(text(e).toLowerCase()) && !finalRe.test(text(e)));
        if(plus) {
          const counter=container.querySelector('.quantity-picker .quantity');
          const current=counter?Number(counter.textContent.trim()):0;
          if(!Number.isFinite(current)||current>qty)return false;
          for(let i=current;i<qty;i++)plus.click();
          return true;
        }
      }
      const card=leaf.closest('button,[role=button]');
      if(card && enabled(card) && !finalRe.test(text(card))) { card.click(); return true; }
    }
    return false;
  }
  function terms() {
    let changed=false;
    for(const e of document.querySelectorAll('input[type=checkbox]')) {
      const label=[...(e.labels||[])].map(l=>l.innerText).join(' ') || e.getAttribute('aria-label') || e.parentElement?.innerText || '';
      if(visible(e) && enabled(e) && !e.checked && /agree|terms|polic(y|ies)|conditions|waiver|consent/i.test(label) && !/marketing|newsletter|promotion|updates|offers|subscribe|sms|text me/i.test(label)) { e.click(); changed=true; }
    }
    return changed;
  }
  function action(args) {
    const current=state();
    if(args.kind==='skip_addon' && current==='addon') {
      const offer=addonOffer();
      if(!offer?.decline || !enabled(offer.decline)) return {acted:false};
      if(args.pending.some(pattern=>new RegExp(pattern,'i').test(text(offer.root)))) return {acted:false};
      offer.decline.click();
      return {acted:true};
    }
    if(current!=='other') return {acted:false,blocked:current};
    if(args.kind==='experience') {
      const re=new RegExp(args.pattern,'i');
      const leaf=leavesFor(re).find(e=>e.closest('article.card'));
      const cardControl=leaf?.closest('article.card')?.querySelector('[action=select]');
      const e=clickable(re) || (visible(cardControl)&&enabled(cardControl)?cardControl:null);
      if(e) { e.click(); return {acted:true}; }
      return {acted:false};
    }
    if(args.kind==='fill') return {acted:fill(args.attendee)};
    if(args.kind==='item') return {acted:selectItem(args)};
    if(args.kind==='terms') return {acted:terms()};
    if(args.kind==='advance') {
      const checkout=[...document.querySelectorAll('[action=checkout]')].find(e=>visible(e)&&enabled(e));
      const e=checkout || clickable(advanceRe);
      if(e && !finalRe.test(text(e))) { e.click(); return {acted:true}; }
    }
    return {acted:false};
  }
  function finalClick() {
    if(state()!=='final') return false;
    const e=finalButton(); if(!e) return false; e.click(); return true;
  }
  return {snapshot,action,finalClick};
})()
