// With scripts running, the home page's demo window waits unopened until the
// demo is live (DeskWindow.tsx): the server's render would show first and
// then change, its columns fitted to the visitor's fonts and its marks placed.
// The root layout runs this before the page is drawn, on the language's home
// page only. The page's scripts start Next.js (`window.next`) before the load
// event, however slowly the page then hydrates: if they have not, they failed,
// and the window opens at once. Should hydration stall, it opens twenty
// seconds after the page has loaded.
export const windowWaitKey = "windowWait";
export const windowWait = (home: string) =>
  `(()=>{if(location.pathname!==${JSON.stringify(home)})return;const h=document.documentElement,open=()=>delete h.dataset.${windowWaitKey};h.dataset.${windowWaitKey}="";addEventListener("load",()=>window.next?setTimeout(open,2e4):open(),{once:true})})()`;
