! 10^6 段の再帰（stackLimit が効いていること）。
program main
  implicit none
  write (*, '(i0)') f(1000000)
contains
  recursive function f(n) result(r)
    integer, intent(in) :: n
    integer(8) :: r
    integer(8), volatile :: pad(8)
    pad(1) = n
    if (n == 0) then
      r = pad(1)
    else
      r = n + f(n - 1) + pad(1) - n
    end if
  end function f
end program main
