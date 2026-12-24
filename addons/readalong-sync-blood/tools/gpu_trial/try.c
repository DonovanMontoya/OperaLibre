#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <time.h>
typedef unsigned long long P; static void *L;
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
#define F(name,...) static int (*name)(__VA_ARGS__);
F(cuInit,unsigned) F(cuDeviceGet,int*,int) F(cuCtxCreate_v2,void**,unsigned,int) F(cuModuleLoadDataEx,void**,const void*,unsigned,int*,void**) F(cuModuleGetFunction,void**,void*,const char*) F(cuMemAlloc_v2,P*,size_t) F(cuMemAllocHost_v2,void**,size_t) F(cuMemcpyHtoD_v2,P,const void*,size_t) F(cuMemcpyDtoH_v2,void*,P,size_t) F(cuCtxSynchronize,void) F(cuLaunchKernel,void*,unsigned,unsigned,unsigned,unsigned,unsigned,unsigned,unsigned,void*,void**,void**)
static void ok(int r,const char*w){if(r){printf("%s: cuda error %d\n",w,r);exit(1);}}
static int cmp(const void*a,const void*b){double x=*(double*)a,y=*(double*)b;return x<y?-1:x>y;}
int main(int argc,char**v){
 L=dlopen("libcuda.so.1",RTLD_NOW); if(!L){puts("no libcuda");return 1;}
 #define G(n) *(void**)&n=dlsym(L,#n);
 G(cuInit)G(cuDeviceGet)G(cuCtxCreate_v2)G(cuModuleLoadDataEx)G(cuModuleGetFunction)G(cuMemAlloc_v2)G(cuMemAllocHost_v2)G(cuMemcpyHtoD_v2)G(cuMemcpyDtoH_v2)G(cuCtxSynchronize)G(cuLaunchKernel)
 double t0=now(); ok(cuInit(0),"init"); int d; ok(cuDeviceGet(&d,0),"device"); void*x; ok(cuCtxCreate_v2(&x,4,d),"context"); double t1=now();
 if(argc<5){puts("try KERNEL.ptx ROWS COLUMNS THREADS");return 1;}int TR=atoi(v[2]),TC=atoi(v[3]),N=atoi(v[4]);FILE*f=fopen(v[1],"r"); static char src[1<<20]; src[fread(src,1,sizeof src-1,f)]=0; fclose(f);
 static char log[16384]; int o[2]={5,6}; void*ov[2]={log,(void*)(size_t)sizeof log}; void*m,*fn; int r=cuModuleLoadDataEx(&m,src,2,o,ov); if(r){puts(log);ok(r,"module");} ok(cuModuleGetFunction(&fn,m,"product"),"function");
 printf("context %.2f s, compiling %.2f s\n",t1-t0,now()-t1);
 int sizes[][3]={{416,512,2048},{416,1024,4096},{416,4096,1024},{416,1024,1024}};
 for(int s=0;s<4;s++){int rows=sizes[s][0],K=sizes[s][1],C=sizes[s][2],R=(rows+TR-1)/TR*TR,z=117; size_t na=(size_t)R*K,nw=(size_t)K*C,no=(size_t)R*C;
  int16_t*a=malloc(na*2);uint8_t*w=malloc(nw),*wp=malloc(nw);srand(1);for(size_t i=0;i<na;i++)a[i]=rand()%511-255;for(size_t i=0;i<nw;i++)w[i]=rand();
  int16_t*ha;int*ho;ok(cuMemAllocHost_v2((void**)&ha,na*2),"host");ok(cuMemAllocHost_v2((void**)&ho,no*4),"host");
  for(int i=0;i<R;i++)for(int k=0;k<K;k++)ha[(size_t)(i/4)*K*4+k*4+i%4]=a[(size_t)i*K+k]; for(int j=0;j<C;j++)for(int k=0;k<K;k++)wp[(size_t)(j/4)*K*4+k*4+j%4]=w[(size_t)k*C+j];
  P A,W,O;ok(cuMemAlloc_v2(&A,na*2),"mem");ok(cuMemAlloc_v2(&W,nw),"mem");ok(cuMemAlloc_v2(&O,no*4),"mem");ok(cuMemcpyHtoD_v2(W,wp,nw),"copy");
  unsigned uk=K,uc=C;int iz=z;void*args[]={&A,&W,&O,&uk,&uc,&iz};double all[31],card[31];
  for(int n=0;n<31;n++){double t=now();ok(cuMemcpyHtoD_v2(A,ha,na*2),"in");ok(cuCtxSynchronize(),"s");double t2=now();ok(cuLaunchKernel(fn,C/TC,R/TR,1,N,1,1,0,0,args,0),"launch");ok(cuCtxSynchronize(),"run");double t3=now();ok(cuMemcpyDtoH_v2(ho,O,no*4),"out");all[n]=now()-t;card[n]=t3-t2;}
  long bad=0;for(int q=0;q<20000;q++){int i=rand()%R,j=rand()%C;long y=0;for(int k=0;k<K;k++)y+=(long)a[(size_t)i*K+k]*((int)w[(size_t)k*C+j]-z);bad+=y!=ho[(size_t)i*C+j];}
  qsort(all,31,8,cmp);qsort(card,31,8,cmp);double g=(double)rows*K*C/1e9;printf("%dx%dx%d: %ld of 20000 sums wrong; card alone %.2f ms = %.0f G products/s; with transfers %.2f ms = %.0f\n",rows,K,C,bad,card[15]*1e3,g/card[15],all[15]*1e3,g/all[15]);}
}
