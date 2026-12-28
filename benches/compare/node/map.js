const m=new Map();for(let i=0;i<200000;i++)m.set(i,i);let a=0;for(let i=0;i<200000;i++)a+=m.get(i)??0;console.log(a)
