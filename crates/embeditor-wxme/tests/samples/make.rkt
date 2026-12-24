#lang racket/base
;; Makes the sample files beside this one, in the current folder:
;;
;;     racket make.rkt
;;
;; With an argument, also saves Racket's own picture of each drawing in that
;; folder, numbered in order, to compare with ours.

(require racket/class racket/gui/base racket/file racket/list file/convertible
         framework
         (only-in xml/xml-snipclass [xml-snip% base-xml-snip%] [snip-class xml-class])
         (only-in xml/scheme-snipclass [scheme-snip% base-scheme-snip%] [snip-class scheme-class])
         (only-in xml/text-snipclass text-box%)
         (prefix-in i: 2htdp/image))

;; Insert strings and snips into an editor.
(define (fill! editor . items)
  (for ([item items])
    (send editor insert item (send editor last-position)))
  editor)

(define (box-of snip . items)
  (apply fill! (send snip get-editor) items)
  snip)

;; DrRacket's own versions of these are part of a plugin.
(define (saved-as snip-class flag base%)
  (class* base% ()
    (super-new)
    (inherit set-snipclass get-editor)
    (set-snipclass snip-class)
    (define/override (write out)
      (send out put flag)
      (send (get-editor) write-to-file out 0 'eof))))
(define xml-snip% (saved-as xml-class 0 base-xml-snip%))
(define scheme-snip% (saved-as scheme-class 1 base-scheme-snip%))

(define (save-as name . items)
  (define t (new text%))
  (send t set-max-undo-history 0)
  (apply fill! t items)
  (send t save-file name 'standard))

(define (picture kind)
  (define bm (make-bitmap 3 2 #f))
  (define dc (new bitmap-dc% [bitmap bm]))
  (send dc set-background "red")
  (send dc clear)
  (define file (make-temporary-file))
  (send bm save-file file kind)
  (define snip (make-object image-snip% (make-object bitmap% file)))
  (define original (make-object image-snip% (open-input-bytes (file->bytes file)) kind))
  (delete-file file)
  (if (eq? kind 'png) snip original))

(define nested (new editor-snip% [editor (new text%)]))

(save-as "boxes.rkt"
         "#lang racket\n; λ and 🐈\n"
         (box-of (new comment-box:snip%) "Two lines\nand " (picture 'png) " a picture")
         "\n(define third "
         (number-snip:make-fraction-snip 1/3 #f)
         ")\n(define photo " (picture 'jpeg) ")\n(define words "
         (box-of (new text-box%) "say \"hi\"\n") ")\n"
         (box-of nested "(+ 1 " (box-of (new editor-snip% [editor (new text%)]) "(* 2 3)") ")")
         "\n"
         (box-of (new xml-snip% [eliminate-whitespace-in-empty-tags? #t])
                 "<a>" (box-of (new scheme-snip% [splice? #f]) "(f)") "</a>")
         "\nend\n")

(define star (i:star 40 'solid "gold"))
(define photo
  (i:freeze (i:beside (i:square 20 'solid "red") (i:above (i:square 10 'solid "blue") (i:square 10 'solid "green")))))

(define drawings
  (list
   (i:circle 20 'solid "red")
   (i:circle 20 'outline "blue")
   (i:ellipse 60 30 100 "purple")
   (i:rotate 30 (i:ellipse 60 30 'solid "dark olive green"))
   (i:scale/xy 2 1 (i:rotate 30 (i:ellipse 30 20 'solid "orange")))
   (i:wedge 40 60 'solid "brown")
   (i:rotate 45 (i:wedge 30 250 'outline "black"))
   (i:rectangle 40 20 'outline "black")
   (i:rotate 20 (i:rectangle 40 20 'solid (i:color 10 100 200 128)))
   star
   (i:radial-star 8 10 30 'outline (i:pen "darkgreen" 4 "solid" "round" "round"))
   (i:rectangle 60 40 'outline (i:pen "red" 5 "long-dash" "butt" "miter"))
   (i:line 40 30 "maroon")
   (i:line -40 30 (i:pen "navy" 6 "dot" "round" "bevel"))
   (i:add-curve (i:rectangle 80 60 'solid "lightgray") 10 10 0 1/2 70 50 0 1/2 "black")
   (i:add-solid-curve (i:rectangle 80 60 'solid "lightgray") 10 10 90 1 70 50 90 1/3 "green")
   (i:pulled-regular-polygon 40 4 1/3 30 'solid "cornflowerblue")
   (i:crop 5 5 25 25 (i:circle 20 'solid "teal"))
   (i:overlay (i:crop 0 0 20 20 star) (i:circle 30 'solid "salmon"))
   photo
   (i:rotate 30 photo)
   (i:scale 3 photo)
   (i:scale/xy 1 2 (i:rotate 30 photo))
   (i:flip-vertical photo)
   (i:flip-horizontal photo)
   (i:flip-horizontal (i:rotate 30 photo))
   (i:flip-horizontal (i:scale 2 (i:rotate 30 photo)))
   (i:beside photo photo (i:rotate 90 photo))
   (i:text "Hello, <you>" 24 "indigo")
   (i:rotate 30 (i:text "Hello" 24 "black"))
   (i:text/font "Bold" 30 "olive" #f 'roman 'italic 'bold #t)
   (i:scale/xy 1 2 (i:text "tall" 18 "red"))
   (i:put-pinhole 20 10 (i:rectangle 40 30 'solid "lightblue"))
   (i:place-image star 10 10 (i:empty-scene 60 40))
   (for/fold ([img i:empty-image]) ([n 12])
     (i:overlay img (i:circle (* 3 (add1 n)) (if (even? n) 'solid 'outline) "tomato")))))

(apply save-as "drawings.rkt"
       "#lang racket\n(require 2htdp/image)\n(define star "
       (send star copy)
       ")\n"
       (append-map (lambda (image) (list image "\n")) drawings))

(define arguments (current-command-line-arguments))
(when (positive? (vector-length arguments))
  (for ([image drawings] [n (in-naturals)])
    (define file (build-path (vector-ref arguments 0) (format "~a.png" n)))
    (display-to-file (convert image 'png-bytes) file #:exists 'truncate)))
