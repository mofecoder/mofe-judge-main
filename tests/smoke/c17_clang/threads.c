/* 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。 */
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
static atomic_int done;
static void *work(void *arg) {
  (void)arg;
  volatile long long s = 0;
  for (int j = 0; j < 10000000; j++) s += j;
  atomic_fetch_add(&done, 1);
  return NULL;
}
int main(void) {
  pthread_t ts[4];
  for (int i = 0; i < 4; i++) pthread_create(&ts[i], NULL, work, NULL);
  for (int i = 0; i < 4; i++) pthread_join(ts[i], NULL);
  printf("%d ok\n", atomic_load(&done));
  return 0;
}
