#!/bin/busybox sh
# Only embedded in the temporary test server image.
{ read -r user && read -r password; } < "$1"
[ "$user" = test ] && [ "$password" = local-fixture ]
