#lang racket/base

;; Loads the images of a program exported by embeditor, which makes this file
;; and replaces it when saving.

(require racket/file
         racket/runtime-path
         (only-in 2htdp/image bitmap/file)
         (only-in mrlib/image-core snipclass-bytes->image))
(provide embeditor-image)

(define-runtime-path folder ".")

(define (embeditor-image name)
  (define file (build-path folder name))
  (cond
    ;; An image made with 2htdp/image: rebuild it exactly.
    [(regexp-match? #rx"[.]rktd$" name) (snipclass-bytes->image (file->bytes file))]
    [(regexp-match? #rx"[.](png|jpg|gif|bmp)$" name) (bitmap/file file)]
    ;; Otherwise bitmap/file would give a tiny blank image.
    [else
     (error 'embeditor-image
            "Racket can't load ~a, and it has no PNG copy; inserting it in embeditor again makes one"
            name)]))
