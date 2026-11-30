package webassets

import "embed"

//go:embed *.html *.js *.css *.svg *.png *.json vendor/*
var FS embed.FS
