package com.acme.shop.service;

public @interface Audited {
    String value() default "";
}
