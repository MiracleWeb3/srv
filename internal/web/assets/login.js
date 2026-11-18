document.querySelector('form').onsubmit=async e=>{
 e.preventDefault();
 const message=document.querySelector('#message'), button=e.target.querySelector('button');
 button.disabled=true;
 try{
  const r=await fetch('login',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({key:document.querySelector('#key').value})});
  if(r.ok){location.reload();return}
  message.textContent=await r.text();
 }catch{message.textContent='Нет связи с сервером'}finally{button.disabled=false}
};
