import json,urllib.request,urllib.parse,concurrent.futures,io,hashlib,os
from PIL import Image
path='apps/bridge/public/catalog/mcp.json'
data=json.load(open(path));servers=data['servers'];os.makedirs('apps/bridge/public/catalog/logos',exist_ok=True)
featured=['github','playwright','notion','context7','slack','brave','filesystem','sentry','stripe','linear']
jobs={}
for s in servers:
 icons=s.pop('icons',[])
 url=next((i.get('src') for i in icons if i.get('src','').startswith('https://') and urllib.parse.urlsplit(i['src']).hostname in {'raw.githubusercontent.com','avatars.githubusercontent.com','github.com'} and not i['src'].lower().endswith('.svg')),None)
 repo=s.get('repository',{}).get('url','')
 # Publisher avatars cover entries whose registry metadata has no raster icon.
 if not url and repo.startswith('https://github.com/'):
  org=repo.split('/')[3]
  if org and org.replace('-','').replace('_','').isalnum():url='https://github.com/'+org+'.png?size=80'
  cached='apps/bridge/public/catalog/logos/'+hashlib.sha256(url.encode()).hexdigest()[:16]+'.png' if url else ''
  if not s['name'] in {'io.github.github/github-mcp-server','io.github.microsoft/playwright-mcp','com.notion/mcp','io.github.upstash/context7','io.github.brave/brave-search-mcp-server','io.github.getsentry/sentry-mcp','com.stripe/mcp','app.linear/linear'} and not os.path.exists(cached):url=None
 if not url:
  publisher={'com.notion/mcp':'makenotion','com.stripe/mcp':'stripe','app.linear/linear':'linear'}.get(s['name'])
  if publisher:url='https://github.com/'+publisher+'.png?size=80'
 if url:jobs.setdefault(url,[]).append(s)
def download(entry):
 url,entries=entry
 try:
  name=hashlib.sha256(url.encode()).hexdigest()[:16]+'.png'
  if os.path.exists('apps/bridge/public/catalog/logos/'+name):
   for s in entries:s['logo']='/catalog/logos/'+name;s['logoSource']=url
   return True
  req=urllib.request.Request(url,headers={'User-Agent':'Bridge-MCP-Catalog/0.1'})
  with urllib.request.urlopen(req,timeout=8) as r:
   raw=r.read(512001)
  if len(raw)>512000:return False
  im=Image.open(io.BytesIO(raw));im.thumbnail((80,80));name=hashlib.sha256(url.encode()).hexdigest()[:16]+'.png';im.convert('RGBA').save('apps/bridge/public/catalog/logos/'+name)
  for s in entries:s['logo']='/catalog/logos/'+name;s['logoSource']=url
  return True
 except Exception:return False
with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
 results=list(pool.map(download,jobs.items()))
json.dump(data,open(path+'.tmp','w'),separators=(',',':'));os.replace(path+'.tmp',path);print('Servers:',len(servers),'Logos:',sum(results),'of',len(jobs))
featured_names={'io.github.github/github-mcp-server','io.github.microsoft/playwright-mcp','com.notion/mcp','io.github.upstash/context7','io.github.brave/brave-search-mcp-server','io.github.getsentry/sentry-mcp','com.stripe/mcp','app.linear/linear'}
json.dump({**data,'servers':[s for s in servers if s['name'] in featured_names]},open('apps/bridge/public/catalog/featured.json','w'),separators=(',',':'))
