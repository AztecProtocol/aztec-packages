#include <mpi.h>
#include <stdio.h>
#include <time.h>
int main(int argc, char **argv) {
  struct timespec a, b; clock_gettime(CLOCK_MONOTONIC, &a);
  int p; MPI_Init_thread(&argc, &argv, MPI_THREAD_MULTIPLE, &p);
  clock_gettime(CLOCK_MONOTONIC, &b);
  printf("MPI_Init_thread took %.2f s\n", (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) / 1e9);
  MPI_Finalize(); return 0; }
