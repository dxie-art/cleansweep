# How the window of the disk image looks. dmgbuild reads this.
files = ["out/Cleansweep.app"]
symlinks = {"Applications": "/Applications"}
background = "package/disk.png"  # and disk@2x.png, for sharp screens
window_rect = ((240, 160), (660, 450))
icon_locations = {"Cleansweep.app": (175, 184), "Applications": (485, 184)}
icon_size = 128
text_size = 13
