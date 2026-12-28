const make=d=>d===0?null:[make(d-1),make(d-1)];const count=t=>t===null?1:count(t[0])+count(t[1]);let a=0;for(let i=0;i<50;i++)a+=count(make(15));console.log(a)
