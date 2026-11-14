import urllib.request,json,time,subprocess,datetime,pathlib,os
pathlib.Path('apps/bridge/public/catalog').mkdir(parents=True, exist_ok=True)
items=[]; cursor=''; seen=set()
while True:
 url='https://registry.modelcontextprotocol.io/v0.1/servers?version=latest&limit=100'+('&cursor='+urllib.parse.quote(cursor) if cursor else '')
 for attempt in range(5):
  try:
   data=json.loads(subprocess.check_output(["curl","-fsSL","--max-time","40",url]));break
  except Exception:
   time.sleep(2)
 else: raise RuntimeError('Registry download failed')
 for row in data['servers']:
  s=row['server']
  if row.get('_meta',{}).get('io.modelcontextprotocol.registry/official',{}).get('status')!='active':continue
  if s['name'] in seen:continue
  seen.add(s['name']);items.append({k:s[k] for k in ['name','title','description','version','remotes','packages','repository','websiteUrl','icons'] if k in s})
 cursor=data.get('metadata',{}).get('nextCursor');print(len(items),flush=True)
 if not cursor:break
json.dump({'source':'https://registry.modelcontextprotocol.io','updated':datetime.date.today().isoformat(),'servers':items},open('apps/bridge/public/catalog/mcp.json.tmp','w'),separators=(',',':'))

os.replace('apps/bridge/public/catalog/mcp.json.tmp','apps/bridge/public/catalog/mcp.json')
