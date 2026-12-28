let xs=Array.from({length:1000000},(_,i)=>i).map(n=>n*2);console.log(xs.filter(n=>n%3===0).reduce((a,n)=>a+n,0))
