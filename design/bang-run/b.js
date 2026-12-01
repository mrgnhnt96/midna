  var O = { line: function (s, t) {
    var cls = s === 'hover' || s === 'wrap' ? ' cmd' : s === 'sent' ? ' sent' : '';
    var tip = s === 'rest' ? '<span class="tip">Hold <b>⌘</b> and click to run it here · right-click for more</span>'
      : (s === 'hover' || s === 'wrap') ? '<span class="tip"><b>Click</b> to type it into the agent and send · <b>⌥-click</b> to put it in the input</span>' : '';
    var after = s === 'sent' ? '<span class="tag ok after">✓ sent</span>' : s === 'queued' ? '<span class="tag q after">queued · runs when the agent stops</span>' : '';
    return '<span class="cmdline' + cls + '" tabindex="0">' + tip + '  ! <span class="t">' + esc(t) + '</span>' + after + (s === 'menu' ? MENU : '') + '</span>';
  } };
