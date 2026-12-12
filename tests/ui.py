from playwright.sync_api import sync_playwright
from pathlib import Path
import time,os
with sync_playwright() as pw:
 b=pw.chromium.launch(executable_path=os.getenv("CHROMIUM"),args=['--no-sandbox','--disable-gpu'])
 page=b.new_page(viewport=dict(width=688,height=485))
 errors=[]
 page.on('pageerror',lambda e: errors.append(str(e)))
 ui=Path(__file__).resolve().parents[1]/'ui'
 html=(ui/'index.html').read_text()
 for key,path in [('TOKENS','native-ui.v2.css'),('STYLE','style.css'),('SCRIPT','script.js')]:
  html=html.replace('__'+key+'__',(ui/path).read_text())
 page.set_content(html.replace('<script>','<script>window.spy=[];window.ipc={postMessage:s=>window.spy.push(JSON.parse(s))};</script><script>'))
 def msg():return page.evaluate('spy.at(-1)')
 def render(jobs,src=[],dest=None):page.evaluate('payload=>window.render(payload)',dict(apps=jobs,limit=0,draft=dict(sources=src,destination=dest),message=""))
 def job(num,state):return dict(id=str(num),source=r'C:\Работа\Съёмка 12 декабря',count=1,sender="native.path",mode="copy",progress=dict(bytes=2480000000,total=4096000000,state=state,completed=0,skipped=0),created=int(time.time()*1000),destination=r'D:\Архив\Материалы',current='Видеоролик.mp4',error='В папке назначения уже есть объект с таким именем' if state=='conflict' else '',speed=71500000)
 render([])

 page.locator('#new').click()
 page.locator('#files').click()
 assert msg()['cmd']=='files'
 render([],['D:\\Фото'],'C:\\Работа')

 page.locator('#submit').click()
 assert msg()==dict(cmd='submit',mode='copy',conflict='ask')
 page.evaluate('document.querySelector("dialog").close()')
 page.emulate_media(color_scheme="dark")
 page.evaluate("window.mock=0;Date.now=()=>window.mock+=500")
 for i in range(60):
  a=job(1,'running');a['speed']=int((64+i%8*3+i%5*4-(30 if i in range(18,25) else 0))*1048576)
  render([a,job(2,'queued')])

 page.get_by_text('Пауза',exact=True).first.click()
 assert msg()['action']=='pause'
 render([job(1,'conflict')])
 page.get_by_role('button',name='Сохранить оба').click()
 assert msg()['action']=='keep'
 render([job(1,'running')])
 page.locator('#mini').click();assert msg()['enabled']==True
 page.set_viewport_size(dict(width=410,height=173))

 assert page.evaluate('document.body.scrollWidth<=innerWidth')
 page.locator('#mini').click()
 page.set_viewport_size(dict(width=395,height=422))
 render([job(1,'done')])
 page.locator('#past').click()
 page.locator('#clear').click()
 assert msg()['cmd']=='clear'
 def preferences(theme,notices,phase):
  page.evaluate('payload=>window.render(payload)',dict(core=dict(theme=theme,notifications=notices),apps=[job(5,phase)],limit=0,draft=dict(sources=[]),message=""))
 preferences("light",True,"running")
 assert page.evaluate('getComputedStyle(document.documentElement).colorScheme')=="light"
 preferences("dark",True,"done")
 assert page.locator("#completion").inner_text()=="Передача завершена"
 preferences("dark",False,"running")
 preferences("dark",False,"done")
 assert not page.locator("#completion").is_visible()
 assert page.evaluate('getComputedStyle(document.documentElement).colorScheme')=="dark"
 assert not errors,errors
 print('UI tests passed')
 b.close()
