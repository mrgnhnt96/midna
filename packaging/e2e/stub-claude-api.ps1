# A stand-in for the Claude API, so a check can run the real Claude Code with no account.
#   powershell -File packaging/e2e/stub-claude-api.ps1 -Port 8765
#
# Every conversation gets the same answer, $Reply. Requests that carry tools (Claude Code's own
# turns, not its small side requests) wait $Think seconds first, so the turn is there to be seen.
# It only listens on localhost and ends with its process.
param([int]$Port = 8765, [int]$Think = 10, [string]$Reply = 'The stub says 40217.')
$ErrorActionPreference = 'Stop'

$listener = New-Object Net.HttpListener
$listener.Prefixes.Add("http://localhost:$Port/")
$listener.Start()
Write-Host "listening on http://localhost:$Port"

function Send($context, [int]$status, [string]$type, [string]$body) {
    $bytes = [Text.Encoding]::UTF8.GetBytes($body)
    $context.Response.StatusCode = $status
    $context.Response.ContentType = $type
    $context.Response.ContentLength64 = $bytes.Length
    if ($context.Request.HttpMethod -ne 'HEAD') { $context.Response.OutputStream.Write($bytes, 0, $bytes.Length) }
    $context.Response.Close()
}
function Event([string]$name, $data) {
    "event: $name`ndata: $(ConvertTo-Json $data -Depth 8 -Compress)`n`n"
}

while ($true) {
    $context = $listener.GetContext()
    try {
        $path = $context.Request.Url.AbsolutePath
        $body = (New-Object IO.StreamReader $context.Request.InputStream, ([Text.Encoding]::UTF8)).ReadToEnd()
        Write-Host "$($context.Request.HttpMethod) $path ($($body.Length))"
        if ($path -eq '/v1/messages/count_tokens') { Send $context 200 'application/json' '{"input_tokens":10}'; continue }
        if ($path -ne '/v1/messages') {
            Send $context 404 'application/json' '{"type":"error","error":{"type":"not_found_error","message":"not in the stub"}}'
            continue
        }
        $model = if ($body -match '"model"\s*:\s*"([^"]+)"') { $Matches[1] } else { 'claude' }
        if ($body -match '"tools"\s*:\s*\[\s*\{') { Start-Sleep $Think }
        $text = @{ type = 'text'; text = $Reply }
        $message = @{ id = "msg_$([guid]::NewGuid().ToString('N'))"; type = 'message'; role = 'assistant'; model = $model
            content = @($text); stop_reason = 'end_turn'; stop_sequence = $null; usage = @{ input_tokens = 10; output_tokens = 10 } }
        if ($body -notmatch '"stream"\s*:\s*true') {
            Send $context 200 'application/json' (ConvertTo-Json $message -Depth 8 -Compress)
            continue
        }
        $message.content = @(); $message.stop_reason = $null
        Send $context 200 'text/event-stream' (-join @(
            Event 'message_start' @{ type = 'message_start'; message = $message }
            Event 'content_block_start' @{ type = 'content_block_start'; index = 0; content_block = @{ type = 'text'; text = '' } }
            Event 'content_block_delta' @{ type = 'content_block_delta'; index = 0; delta = @{ type = 'text_delta'; text = $Reply } }
            Event 'content_block_stop' @{ type = 'content_block_stop'; index = 0 }
            Event 'message_delta' @{ type = 'message_delta'; delta = @{ stop_reason = 'end_turn'; stop_sequence = $null }; usage = @{ output_tokens = 10 } }
            Event 'message_stop' @{ type = 'message_stop' }))
    } catch {
        # Claude Code hung up on a request; the next one is what matters.
        Write-Host "  $_"
    }
}
