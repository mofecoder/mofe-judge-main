! Fortran には標準のスレッドが無い（OpenMP は使わない）ので、他の言語の threads と同じ計算を逐次で行う。
program main
  implicit none
  integer :: i, j, done
  integer(8), volatile :: s
  done = 0
  do i = 1, 4
    s = 0
    do j = 0, 9999999
      s = s + j
    end do
    done = done + 1
  end do
  write (*, '(i0, a)') done, ' ok'
end program main
