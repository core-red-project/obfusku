const s=n=>n===0?0:n+s(n-1);try{console.log(s(200000))}catch(e){console.log(e.name)}
