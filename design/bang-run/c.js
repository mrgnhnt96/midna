  var PLAY = '<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2 1l7 4-7 4z" fill="currentColor"/></svg>';
  var OLD = 'git push origin feat/lens-ledger';
  function row(cls, g, text, extra) { return '<span class="cmdline' + cls + '">' + g + '  ! ' + esc(text) + (extra || '') + '</span>'; }
  var O = { line: function (s, t) {
    var live = '<span class="g" aria-hidden="true">' + PLAY + '</span>';
    var tip = '<span class="tip">Click to run · drag to select</span>';
    var lab = ' role="button" tabindex="0" aria-label="Run in this terminal: ' + esc(t) + '"';
    if (s === 'sent') return '<span class="cmdline sent" aria-label="Sent"><span class="g ok" aria-hidden="true">✓</span>  ! ' + esc(t) + '<span class="after ok">sent 14:02</span></span>';
    if (s === 'queued') return '<span class="cmdline queued" role="button" tabindex="0" aria-label="Queued until lens review stops. Click to cancel"><span class="g q" aria-hidden="true">◷</span>  ! ' + esc(t) + '<span class="after q">queued · click to cancel</span></span>';
    if (s === 'stale') return '<span class="cmdline old"><span class="g stale" aria-hidden="true">' + PLAY + '</span>  ! ' + esc(t) + '</span>';
    var cls = s === 'hover' || s === 'wrap' || s === 'menu' ? ' live is-hover' : ' live';
    return '<span class="cmdline' + cls + '"' + lab + '>' + live + '  ! ' + esc(t) + (s === 'menu' ? '' : tip) + (s === 'menu' ? menu(t) : '') + '</span>';
  } };
