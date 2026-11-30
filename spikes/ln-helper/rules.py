# Print the Local Network rules macOS keeps (nehelper's NEPathRule list) whose signing
# identifier or path contains a pattern. The file is world-readable; nothing here writes.
#   python3 -I rules.py [pattern]
import plistlib, sys
d = plistlib.load(open('/Library/Preferences/com.apple.networkextension.plist', 'rb'))
objs = d['$objects']
def v(x):
    if isinstance(x, plistlib.UID):
        x = objs[x.data]
    return None if x == '$null' else x
pat = sys.argv[1] if len(sys.argv) > 1 else 'midna'
for o in objs:
    if isinstance(o, dict) and 'SigningIdentifier' in o:
        sid, path = v(o['SigningIdentifier']), v(o.get('Path'))
        if pat in str(sid) + str(path):
            state = 'allowed' if o['MulticastPreferenceSet'] and not o['DenyMulticast'] else \
                    'denied' if o['MulticastPreferenceSet'] else 'unset'
            print(f"{sid}  {state}  path={path}")
