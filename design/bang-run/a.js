  var O = { line: function (s, t) {
    var cls = s === 'hover' || s === 'menu' || s === 'wrap' ? ' is-hover' : s === 'sent' ? ' sent' : s === 'queued' ? ' queued' : '';
    var acts = s === 'sent' ? '<span class="tag ok">✓ Sent to lens review</span>'
      : s === 'queued' ? '<span class="tag q">Queued · runs when the agent stops</span><button class="btn sec">Cancel</button>'
      : '<button class="btn pri" title="Type it into the agent and send (↩)">▶ Run</button><button class="btn sec" title="Copy (⌘C)">Copy</button>';
    return '<span class="cmdline' + cls + '" tabindex="0">  ! ' + esc(t) + '<span class="acts">' + acts + '</span>' + (s === 'menu' ? MENU : '') + '</span>';
  } };
