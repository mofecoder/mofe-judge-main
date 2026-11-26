program main
  implicit none
  integer(8) :: a, b
  character(len=64) :: s
  read (*, *) a, b
  read (*, *) s
  write (*, '(i0)') a + b
  write (*, '(a)') trim(s)
end program main
